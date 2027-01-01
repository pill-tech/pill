// A window's pieces, read into what a thread draws: the member's messages,
// and each turn of an agent as its blocks (a run of work folded to one line,
// its words, a helper, an ask, what changed).

import { startOf } from "@pill/sync";
import type { Piece, Row } from "@pill/sync";
import { senderOf } from "../chat/group";
import type { ChannelAddress } from "../chat/group";
import { RAW_ID } from "../shell/refusals";
import { mayCarryAttached, splitDescriptors } from "../attach/format";
import type { SentFile } from "../attach/format";
import { SELF_SENT, systemSummary, templateSummary } from "./systemMessage";
import { parseConsult, parsePeerAnswer, parsePeerAsk } from "./peerConsultBlocks";
import type { ConsultBlock, PeerAnswerBlock, PeerAskBlock } from "./peerConsultBlocks";
import { took } from "../times";
import { PASCAL_LEAD, bareToolId, humanizeJobCommand, isBoilerplate, isInternalAction, jobTitleIsCode, readCategory, readToolId, readVisibility, saidJob, settleProgressiveLabel, summarizeWork } from "./actionLanguage";
import type { ActionCategory, ActionVisibility } from "./actionLanguage";
import { codeModeSource, isCodeModeCall, readCodeModeCalls, readCreatedEntities, readImages, readInnerCalls, readInnerPast, readInnerTools, readIntegration, stripScriptWrapper, unsettledError } from "./codeMode";
import { creatingTool, kindOfId, madeKinds } from "../attach/entityIds";
import type { CodeModeCall, CodeModeStep } from "./codeMode";
import { readRowHint } from "./rowHint";
import type { RowHint } from "./rowHint";
import { stateWords } from "./lineage";
import { t as say } from "../i18n/t";
import "../i18n/catalogs/en/thread";
import "../i18n/catalogs/en/threadBoot";
import type { Key } from "../i18n/types";

export type { ConsultBlock, PeerAnswerBlock, PeerAskBlock } from "./peerConsultBlocks";

const ATT_ID = /^att_[0-7][0-9A-HJKMNP-TV-Z]{25}$/;

/**
 * The files a message carried, each once, first to last: those its entry keeps (`files`), then any a node once wrote
 * into its words as descriptors (`recovered`) that the entry does not keep already.
 */
export function filesOf(kept: unknown, recovered: SentFile[]): SentFile[] {
  const out: SentFile[] = [];
  const seen = new Set<string>();
  for (const f of Array.isArray(kept) ? (kept as Array<Record<string, unknown>>) : []) {
    if (!f || typeof f.id !== "string" || !ATT_ID.test(f.id) || typeof f.name !== "string" || seen.has(f.id)) continue;
    seen.add(f.id);
    out.push({ id: f.id, name: f.name, mime: typeof f.mime === "string" ? f.mime : "" });
  }
  for (const f of recovered) if (!seen.has(f.id)) (seen.add(f.id), out.push(f));
  return out;
}

/**
 * A script's steps past those its entry keeps, for what a thread reads again as its calls return (`settledWrites`,
 * `settledRenders`). Which tool each was is not said, only every tool the script called (`tools`). A step is counted as
 * it starts, so while the script runs all but the newest are taken as `settled`; its own return counts one more.
 *
 * The node names the first 32 different tools (`CODE_MODE_TOOLS_KEPT`), so one a script first calls after 32 others is
 * not in `tools`: what it wrote is read as the turn ends, or at the thread's next timed read. The cap stays so. To keep
 * such a name past it the node would need its own copy of what the app reads again for (`WRITE_TOOL`, `RENDER_TOOL`),
 * to go stale apart from it, and no cap would put every name on each piece the entry is said again in, for a script of
 * more than 32 different tools.
 */
export interface StepsPast {
  tools: readonly string[];
  settled: number;
}

export interface WorkItem {
  kind: "thought" | "action";
  text: string;
  state?: string;
  /** An action's piece: what it was given and what it returned are kept beside the transcript under it. */
  seq?: number;
  /** Its place for as long as it is drawn: its block, which every piece of it shares (a seq changes as it runs). */
  key: string;
  /** When it started (its block's first piece), and when it last moved (its newest: an action's return). */
  at: number;
  end: number;
  /** What kind of thing an action did, its tool and whether it is the harness's own plumbing, when the node said so (AN-2). */
  category?: ActionCategory;
  toolId?: string;
  visibility?: ActionVisibility;
  /** The integration it used (`cloudflare`, a custom plugin's `com.example.desk`), when the node said so: its icon. */
  integration?: string;
  /** What its folded line says beside its words (whom or where, how many), when the node said so. */
  rowHint?: RowHint;
  /**
   * A Code Mode script's own call (codeMode.ts): the tools it called inside (canonical ids, each once), a compact line
   * for each call, and the entities those calls made. Only where the node said them.
   */
  innerTools?: string[];
  innerCalls?: CodeModeStep[];
  createdEntities?: string[];
  /** How many steps the script took past those `innerCalls` holds. */
  innerPast?: number;
  /** The pictures it returned, each a file its machine keeps: drawn under its line. */
  images?: string[];
  /**
   * One call a Code Mode script made, drawn as an action of its own (`expandCodeModeWork`): its step's id in the
   * script's trace (its detail is the script's, `seq`, projected to the step: `stepDetailOf`), and its file.
   */
  codeModeStepId?: string;
  stepPath?: string;
  /** How the script of that call, or of the pictures' line, stands, while it is not simply done: its detail holds its calls only once it closed. */
  scriptState?: "running" | "failed";
  /**
   * A line that is no action of its own but stands for this many more: a script's steps past those its entry keeps
   * ("+8 more steps", nothing to open), or 0 for the pictures it showed.
   */
  more?: number;
  /** On that counted line, where the script's entry names its tools: how far those steps have come. */
  past?: StepsPast;
}

export { readIntegration };

/** What an action's entry may say of it besides its words and state: each kept only where the entry says it. */
type ActionMeta = Pick<WorkItem, "category" | "toolId" | "visibility" | "integration" | "rowHint" | "innerTools" | "innerCalls" | "createdEntities" | "innerPast" | "images">;
/** Those facts by name: an action said again drops each before it takes what the node says of it now. */
const ACTION_FACTS = ["category", "toolId", "visibility", "integration", "rowHint", "innerTools", "innerCalls", "createdEntities", "innerPast", "images"] as const;

/** An action's kind, tool, visibility and integration, and a Code Mode script's inner calls, as its entry says them: only those it says. */
export function actionMeta(e: Row): ActionMeta {
  const out: ActionMeta = {};
  const category = readCategory(e.category);
  if (category) out.category = category;
  const toolId = readToolId(e.tool_id);
  if (toolId) out.toolId = toolId;
  const visibility = readVisibility(e.visibility);
  if (visibility) out.visibility = visibility;
  const integration = readIntegration(e.integration);
  if (integration) out.integration = integration;
  const rowHint = readRowHint(e.row_hint);
  if (rowHint) out.rowHint = rowHint;
  const innerTools = readInnerTools(e.inner_tools);
  if (innerTools.length) out.innerTools = innerTools;
  const innerCalls = readInnerCalls(e.inner_calls);
  if (innerCalls.length) out.innerCalls = innerCalls;
  const createdEntities = readCreatedEntities(e.created_entities);
  if (createdEntities.length) out.createdEntities = createdEntities;
  const innerPast = readInnerPast(e.inner_past);
  if (innerPast) out.innerPast = innerPast;
  const images = readImages(e.images);
  if (images.length) out.images = images;
  return out;
}

/** How many calls of `tool` a Code Mode script made: its trace's count, else one where its inner tools name it. */
export function callsInsideCount(item: Pick<WorkItem, "innerTools" | "innerCalls">, tool: string): number {
  const traced = item.innerCalls?.filter((c) => c.toolId === tool).length ?? 0;
  if (traced) return traced;
  return item.innerTools?.includes(tool) ? 1 : 0;
}

/**
 * A subagent of the harness's own, as its call says it: what it was asked, how far it has got, and the subagents it
 * started in turn (`children`, to any depth). `id`, `state` and `children` are there only when the node said them: a
 * call from before it did reads as it always has.
 */
export interface SubagentRun {
  id?: string | null;
  task: string;
  model: string | null;
  steps: number;
  failed: number;
  last: string | null;
  /** `running`, `done` or `failed`, when the node says it apart from the call's own state. */
  state?: string | null;
  children?: SubagentRun[];
}

/**
 * Every block but a run of work (which says `from` and `to`) carries when it started (`at`) and last moved (`end`); for
 * a question between sessions, its late answer and a second opinion, `at` is when it was asked, as their cards say
 * (`peerConsultBlocks`), and `end` the last piece that said it again.
 */
export type Block =
  | { kind: "work"; key: string; items: WorkItem[]; from: number; to: number; open: boolean }
  | { kind: "text"; key: string; text: string; open: boolean; at: number; end: number }
  | { kind: "helper"; key: string; thread: string; state: string; at: number; end: number }
  /**
   * A harness subagent's card. `background`: its turn said it ended while its call still said it ran. The node closes
   * every call that never returned before it ends a turn (`entries.rs` `end_turn`), so one still running then is a
   * subagent whose call returned and that works on past the turn (gap G1, until `SubagentRun.background` is on the wire).
   */
  | { kind: "agent"; key: string; item: WorkItem; run: SubagentRun; at: number; end: number; background?: boolean }
  | { kind: "ask"; key: string; ask: string; at: number; end: number }
  | { kind: "changes"; key: string; summary: string; point: string; at: number; end: number }
  | { kind: "note"; key: string; text: string; at: number; end: number }
  /**
   * The harness compacted its context: one fold (`CompactionRow`) that opens to how many tokens it held before and
   * after (`null` where the harness did not say), what set it off (`auto`, `manual`) and the summary it went on from.
   */
  | { kind: "compaction"; key: string; before: number | null; after: number | null; trigger: string | null; summary: string; at: number; end: number }
  /** A question between threads, asked by this one or of it, and a late answer to one: drawn by `PeerCard` (T2). */
  | (PeerAskBlock & { end: number })
  | (PeerAnswerBlock & { end: number })
  /** A second opinion from another model: drawn by `ConsultCard` (T2). */
  | (ConsultBlock & { end: number })
  /**
   * A tool call in the background, as one quiet line where it started and one where it ended (T4): never a card. Made
   * from the thread's job rows and placed by time (`withBackground`), since no entry says it (gap G3).
   */
  | { kind: "background"; key: string; job: string; label: string; edge: "start" | "end"; state: string; log: string | null; took: number | null; at: number; end: number }
  /** A discussion this thread opened with Hive: one quiet line that opens it (S6; `withDiscussions`). */
  | { kind: "discussion"; key: string; thread: string; title: string; project: string | null; at: number; end: number }
  /**
   * An agent's suggestion to set an integration up (Integrations 8.1): its card, where the agent asked. From its tool
   * call (`seq`, read for what it was given and returned) or from an entry the hub wrote (`entry`).
   */
  | { kind: "integration_suggest"; key: string; seq: number | null; state: string; entry: Row | null; at: number; end: number }
  /** A thread's request for an integration its place cannot use (8.2): its tool call, where the request's card stands. */
  | { kind: "integration_request"; key: string; seq: number | null; state: string; at: number; end: number };

/**
 * What every turn carries besides: the earliest seq of the pieces folded into it (`p.first || p.seq`), so the turns
 * drawn say, read at once, the earliest piece the reader has on screen (the reader-aware front cut, `reading`): the
 * least of them, since a message drawn before its turn's header or a seam (divider, handoff) stands before turns of
 * earlier pieces. Every turn `read` makes is stamped. Lines laid in by time (background jobs, discussions) are no turns
 * of their own: they are blocks put into an agent's turn (`placeByTime`, `withDiscussions`), which keeps its stamp.
 * Optional only for turns made by hand (test fixtures) or any later turn made of no piece: should none drawn hold one,
 * `Thread.tsx`'s `reading` takes the next turn below that does.
 */
export type TurnSeq = { firstSeq?: number };

export type Turn = TurnSeq &
  (
  | {
      kind: "me";
      key: string;
      text: string;
      at: number;
      from: Row | null;
      mentions: Row[];
      files?: SentFile[];
      /** The channel it came in on, by its name; none from the app, a thread, or from before it was kept. */
      via?: string;
      /** Written by the member in the app, not on a channel. */
      in_app?: boolean;
      /** Who sent it on its channel: one of a group's people, or the contact. None from the app, or an older node. */
      via_from?: ChannelAddress;
      /** Whether `thread.send_attached` wrote it (#44299 N6): the hub's own word on whether it may carry a block. None from an older hub. */
      attached?: boolean;
      /** What the hub called who sent it when it came in: a fallback, the name resolved live wins. */
      sender_name?: string;
    }
  /**
   * A message the hub or the record wrote to the thread (a check-in, an answer to an ask, a wake, a turn taken up
   * again), or one the thread sent itself ("Sent by this thread"): drawn inline as a quiet row that says it in a line
   * (`summary`), its words a tap away. Never a member's.
   */
  | {
      kind: "sys";
      key: string;
      summary: string;
      text: string;
      at: number;
      from: Row | null;
      files?: SentFile[];
      /** What its words tagged (roles, models, projects), drawn with them; only when there are any. */
      mentions?: Row[];
      /** Whether `thread.send_attached` wrote it (a Page's, a routine's, the hub's): its block is drawn as chips. */
      attached?: boolean;
    }
  /**
   * A message another agent's thread sent this one (`senderThread`): drawn inline, as a system row is, under the name
   * of the thread it came from, never as the member's own.
   */
  | {
      kind: "agent";
      key: string;
      senderThread: string;
      text: string;
      at: number;
      from: Row | null;
      mentions: Row[];
      files?: SentFile[];
      /** Whether `thread.send_attached` wrote it: false for an agent's plain `thread.send`, whose block is its words. */
      attached?: boolean;
      /**
       * On a queued row that holds several agents' messages, taken together by a turn: how many, and the threads that
       * sent them, the first to write first (`coalesced_from`; "" for one this device may not know). `senderThread` is
       * then only the first of them, never who the row is from.
       */
      batch?: { messages: number; from: string[] };
    }
  | {
      kind: "ag";
      key: string;
      /** The key of the turn's first part: a message that steers it mid-turn is drawn where it was sent, between parts. */
      head: string;
      harness: string | null;
      model: string | null;
      at: number;
      end: number;
      blocks: Block[];
      live: boolean;
      how: string | null;
      /** Why it did not complete, in the words of whoever ended it: on the part that closed the turn only. */
      error: string | null;
      /** The seq of the piece that ended the turn, on the part that closed it: a failure's identity, which no slide of
       * the window changes (a turn whose start has slid out is keyed anew by its first piece left). */
      ended: number | null;
      /** The `seq` of the thread's newest channel send when the turn ended, as its end mark says, on the part that closed
       * it: every send of the turn is in hand once the sends fetched reach it. Null: not said (a page read back, an older
       * hub, a turn not ended), and the client goes by when the sends were made. */
      sentSeq?: number | null;
    }
  /**
   * Where the thread's harness session began again in place (`EntryBody::Note` with a `divider`): its context cleared
   * (`Context cleared`, no earlier message replayed) or its session rotated with a brief (`Session rotated`). Drawn
   * between turns as a quiet full-width rule; `detail` is pill.dev's note, `at` when it began.
   */
  | { kind: "divider"; key: string; label: DividerLabel; detail: string; at: number }
  /**
   * Where the thread went on in another harness, model, effort, place or account (`EntryBody::Handoff`): a seam between
   * turns, as a divider is, that opens on what was carried. Said again in place as it settles (`running`, then `done`
   * or `failed`), under its first key.
   */
  | HandoffTurn
  /** Where the member had read to when the thread came on screen (`reading.ts`): the replies under it are new to them. */
  | { kind: "fresh"; key: string; at: number; count: number }
  );

/** What a session divider says: a context cleared, or a session rotated. */
export type DividerLabel = "Context cleared" | "Session rotated";
/** A divider's words as they are drawn: its label is kept on the turn in English, whatever the app speaks. */
export const dividerSaid = (label: DividerLabel): string => (label === "Context cleared" ? say("thread.note.divider.cleared") : say("thread.note.divider.rotated"));

/** One end of a handoff (`HandoffEnd`): a model (in a harness, at an effort), a place or an account. */
export type HandoffEndOf = { kind: "model"; model: string; harness: string | null; effort: string | null } | { kind: "place"; place: string } | { kind: "account"; account: string } | { kind: "unknown" };

/** How a handoff's history was carried (`HandoffMode`); null from an older hub, or for a move of place or account. */
export type HandoffModeOf = "in_place" | "resumed_delta" | "verbatim" | "pruned" | "compacted" | "recovery";

export interface HandoffTurn {
  kind: "handoff";
  /** The earliest piece folded into it (`TurnSeq`). */
  firstSeq?: number;
  key: string;
  seq: number;
  at: number;
  end: number;
  from: HandoffEndOf;
  to: HandoffEndOf;
  state: "running" | "done" | "failed";
  mode: HandoffModeOf | null;
  carriedTokens: number | null;
  targetWindow: number | null;
  carried: string[];
  leftOut: string[];
  generation: number | null;
  fromSlot: string | null;
  toSlot: string | null;
}

/** A seam between turns, never a turn or a message: a session divider, a handoff, or where the member had read to. */
export const isSeam = (t: Turn): t is Extract<Turn, { kind: "divider" | "handoff" | "fresh" }> => t.kind === "divider" || t.kind === "handoff" || t.kind === "fresh";

const HANDOFF_MODES: readonly HandoffModeOf[] = ["in_place", "resumed_delta", "verbatim", "pruned", "compacted", "recovery"];
const count = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null);
const words = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string" && !!x.trim()).map((x) => x.trim()) : []);

/** One end of a handoff as the entry says it; an older hub's model end may name no harness. */
export function handoffEndOf(v: unknown): HandoffEndOf {
  const e = (v && typeof v === "object" ? v : {}) as Row;
  const t = (x: unknown) => (typeof x === "string" ? x.trim() : "");
  if (e.kind === "model" && t(e.model)) return { kind: "model", model: t(e.model), harness: t(e.harness) || null, effort: t(e.effort) || null };
  if (e.kind === "place" && t(e.place)) return { kind: "place", place: t(e.place) };
  if (e.kind === "account" && t(e.account)) return { kind: "account", account: t(e.account) };
  return { kind: "unknown" };
}

/** A handoff entry's facts (`EntryBody::Handoff`), everything an older hub leaves out read as unknown. */
export function handoffOf(e: Row): Omit<HandoffTurn, "kind" | "key" | "seq" | "at" | "end"> {
  const state = e.state === "done" || e.state === "failed" ? e.state : "running";
  const mode = HANDOFF_MODES.includes(e.mode as HandoffModeOf) ? (e.mode as HandoffModeOf) : null;
  const slot = (x: unknown) => (typeof x === "string" && x.trim() ? x.trim() : null);
  return {
    from: handoffEndOf(e.from),
    to: handoffEndOf(e.to),
    state,
    mode,
    carriedTokens: count(e.carried_tokens),
    targetWindow: count(e.target_window),
    carried: words(e.carried),
    leftOut: words(e.left_out),
    generation: count(e.generation),
    fromSlot: slot(e.from_slot),
    toSlot: slot(e.to_slot),
  };
}

/**
 * The divider a transcript note stands for, if it marks a session begun again in place: the node says which
 * (`divider`); a note from a node before it did is known by the words it wrote (`ROTATION_NOTE_TEXT`, the clear's
 * `CLEAR_NOTE_TEXT`, in `node/src/drive.rs`). Any other note is none.
 */
export function dividerOf(e: Row): DividerLabel | null {
  if (e.divider === "cleared") return "Context cleared";
  if (e.divider === "rotated") return "Session rotated";
  const text = typeof e.text === "string" ? e.text.trimStart() : "";
  if (text.startsWith("Context cleared:")) return "Context cleared";
  if (text.startsWith("New session: this thread's agent continues on a fresh harness session")) return "Session rotated";
  return null;
}

const s = (v: unknown) => (typeof v === "string" ? v : "");
const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);

/** The integration tools whose call stands as a card of its own, by the hub's label for each (its `ToolSpec.label`). */
const INTEGRATION_CARDS: Readonly<Record<string, "integration_suggest" | "integration_request">> = {
  "Suggested integrations": "integration_suggest",
  "Suggesting integrations": "integration_suggest",
  "Asked for an integration": "integration_request",
  "Asking for an integration": "integration_request",
};

/** The card each integration tool draws, by its tool id (AN-2 `tool_id`, the Pill server's prefixes taken off). */
const INTEGRATION_TOOLS: Readonly<Record<string, "integration_suggest" | "integration_request">> = {
  integration_suggest: "integration_suggest",
  integration_request_access: "integration_request",
};

/**
 * Whether a tool call is one of the integration tools a thread draws as a card (Integrations 8.1, 8.2). Its tool id,
 * when the node says one, decides alone: a narrated line quotes what it was given ("Searched for
 * integration_suggest"), never a tool. A call from before AN-2 is read by the hub's label, running or done, or by the
 * tool's own name where the node had no label for it (`pill: integration_suggest`).
 */
export function integrationCardOf(label: string, toolId?: string): "integration_suggest" | "integration_request" | null {
  if (toolId && toolId.trim()) return INTEGRATION_TOOLS[bareToolId(toolId)] ?? null;
  const l = label.trim();
  if (INTEGRATION_CARDS[l]) return INTEGRATION_CARDS[l];
  if (/(^|[\s:_.])integration_suggest$/.test(l)) return "integration_suggest";
  if (/(^|[\s:_.])integration_request_access$/.test(l)) return "integration_request";
  return null;
}

/**
 * The subagent a call started, when it started one: the node says so on the call (`subagent`); a call from before it
 * did is known by the name every harness gives its spawn ("Agent: Scan the repo").
 */
export function subagentOf(entry: Row): SubagentRun | null {
  const raw = entry.subagent;
  const run = raw && typeof raw === "object" && !Array.isArray(raw) ? (raw as Row) : null;
  const label = s(entry.label);
  const named = /^Agent(?::\s+(.*))?$/s.exec(label);
  if (!raw && !named) return null;
  const out = readSubagentRun(run ?? {}, 0, new Set());
  out.task = out.task || (named?.[1] ?? "").trim();
  return out;
}

/** How deep a subagent's own subagents are read: a malformed or looping payload stops here. */
export const SUBAGENT_DEPTH = 12;

/**
 * One subagent as the node writes it, its children read the same way, depth first. A child deeper than
 * `SUBAGENT_DEPTH`, one that is not an object, or one whose id an ancestor already has (a loop) is left out.
 */
export function readSubagentRun(run: Row, depth = 0, ancestors: ReadonlySet<string> = new Set()): SubagentRun {
  const out: SubagentRun = {
    task: s(run.task),
    model: s(run.model) || null,
    steps: n(run.steps),
    failed: n(run.failed),
    last: s(run.last) || null,
  };
  const id = s(run.id);
  if (id) out.id = id;
  const state = s(run.state);
  if (state) out.state = state;
  if (Array.isArray(run.children) && depth < SUBAGENT_DEPTH) {
    const seen = id ? new Set([...ancestors, id]) : ancestors;
    const kids: SubagentRun[] = [];
    for (const c of run.children as unknown[]) {
      if (!c || typeof c !== "object" || Array.isArray(c)) continue;
      const cid = s((c as Row).id);
      if (cid && seen.has(cid)) continue;
      kids.push(readSubagentRun(c as Row, depth + 1, seen));
    }
    if (kids.length) out.children = kids;
  }
  return out;
}

type Ag = Extract<Turn, { kind: "ag" }>;

/** A message drawn as a turn of its own: the member's, the hub's, or another agent's. */
const isMessageTurn = (t: Turn): boolean => t.kind === "me" || t.kind === "sys" || t.kind === "agent";

/** An action that never said it ended, settled with its turn: its state, and its line in the past tense. */
function settleItem(item: WorkItem, state: "done" | "failed"): void {
  item.state = state;
  item.text = settleProgressiveLabel(item.text);
}

/** A harness subagent's run, and its own subagents', settled with the turn its call was in. */
function settleRun(run: SubagentRun, state: "done" | "failed", depth: number): void {
  if (run.state === "running" || run.state === "queued") run.state = state;
  if (run.last) run.last = settleProgressiveLabel(run.last);
  if (depth <= SUBAGENT_DEPTH) for (const c of run.children ?? []) settleRun(c, state, depth + 1);
}

/**
 * A turn that is over, in every part of it (a steer splits one turn into parts that share its `head`): what still said it
 * ran never will now. Each running action is settled (`state`, its line in the past tense) and each run of work closed,
 * so no spinner is left in a turn that is over. A harness subagent whose call still runs is read as the node closes a
 * turn (`entries.rs` `end_turn`):
 * - `ended`: the turn said it ended. The node closed every call that never returned before saying so (and, for a cut
 *   turn, every subagent still working too), so a call still running here is a subagent in the background: its call
 *   returned and it works on past the turn. It is never settled; it is marked `background` (`subagentMode`).
 * - `lost`: the next turn started with no end said for this one (its node lost, its end never kept). Nothing closed
 *   its calls, so each subagent whose call still runs is settled with its own run, theirs too.
 * A helper thread ends on its own: never touched.
 */
function settleTurn(turns: readonly Turn[], head: string, state: "done" | "failed", how: "ended" | "lost"): void {
  // A turn's parts are the newest in the run (a turn ends, or the next starts, before any later one is drawn): read
  // back from the end to its first part, whose key is its head.
  for (let i = turns.length - 1; i >= 0; i--) {
    const t = turns[i]!;
    if (t.kind !== "ag" || t.head !== head) continue;
    for (const b of t.blocks) {
      if (b.kind === "work") {
        b.open = false;
        for (const i of b.items) if (i.kind === "action" && i.state === "running") settleItem(i, state);
      } else if (b.kind === "agent" && b.item.state === "running") {
        if (how === "ended") {
          b.background = true;
        } else {
          settleItem(b.item, state);
          settleRun(b.run, state, 0);
        }
      }
    }
    if (t.key === head) break;
  }
}

type Placed = { item: WorkItem; work: Extract<Block, { kind: "work" }>; turn: Ag } | { agent: Extract<Block, { kind: "agent" }>; turn: Ag };
/** A question between sessions, its late answer, or a second opinion: said again in place as it moves on. */
type Card = PeerAskBlock | PeerAnswerBlock | ConsultBlock;
/** A card as its turn holds it: with when it last moved. */
type CardBlock = Extract<Block, { kind: "consult" | "peer_ask" | "peer_answer" }>;

/**
 * What a card is, whatever block it came under: its question (and which end of it) or its consult's turn. Each
 * follow-up of a consult is a card of its own, where it was asked; a turn said again (running, then paused or done)
 * changes in place.
 */
const cardId = (c: Card): string => (c.kind === "consult" ? `consult:${c.consultId}:t${c.turn}` : c.kind === "peer_ask" ? `peer_ask:${c.askId}:${c.direction}` : `peer_answer:${c.askId}`);

/** Whether an entry stamps when it was asked itself, as the record does (`asked_at`, `started_at`), or one written by hand does (`at`). */
const stamped = (e: Row): boolean => ["asked_at", "askedAt", "started_at", "startedAt", "at"].some((k) => typeof e[k] === "number" && Number.isFinite(e[k]) && (e[k] as number) > 0);

/** Who a message came from, read from its entry: the hub (`sys`), another agent's thread (`agent`), or a person (`me`). */
export type MessageKind = "me" | "sys" | "agent";

/**
 * Whose a message is, as a thread draws it. `threadId`: the thread it is read in; `text`: its words; `legacyChannel`:
 * whether that thread talks with someone on a line (a channel's or a contact's thread).
 * - The hub's own (`from: { kind: "system" }`): a system row.
 * - One that names this thread itself as who it is from, with no channel it came in on: what the thread sent itself
 *   (`thread_send`, `thread_steer`, ...), which a hub before it said so told as the thread's own. A system row, summed
 *   up by the hub's template its words were written from, else as sent by this thread (`SELF_SENT`). A message a
 *   channel brought in names the thread too (the hub hands a contact's message to their thread as its own), so one
 *   with `via` is never the hub's; nor, in a channel's or a contact's thread, is one from before the hub kept `via`
 *   with no template's words (a person's words): the member's side there, as before.
 * - One another thread sent, with no channel it came in on: an agent's row.
 * - Everything else (a member's, a contact's, one a channel brought in, one from before any of this was kept): the
 *   member's side, as it always was.
 */
export function messageKind(from: Row | null | undefined, via: unknown, threadId?: string, text = "", legacyChannel = false): MessageKind {
  return classify(from, via, threadId, text, legacyChannel).kind;
}

/** `messageKind`, with the summary a message from before the hub said whose it was was told apart by: read once. */
function classify(from: Row | null | undefined, via: unknown, threadId: string | undefined, text: string, legacyChannel = false): { kind: MessageKind; summary?: string } {
  const channel = typeof via === "string" && via.length > 0;
  if (from?.kind === "system") return { kind: "sys" };
  if (from?.kind !== "thread" || channel) return { kind: "me" };
  const thread = from.thread;
  if (typeof thread !== "string" || thread.length === 0) return { kind: "me" };
  if (threadId && thread === threadId) {
    const summary = templateSummary(text);
    if (summary !== null) return { kind: "sys", summary };
    return legacyChannel ? { kind: "me" } : { kind: "sys", summary: SELF_SENT };
  }
  return { kind: "agent" };
}

/** A token count the harness said: a positive whole number, else none. */
const tokensOf = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v > 0 ? Math.round(v) : null);

/** What a compaction entry says: its token counts before and after, what set it off, and the summary it went on from. */
export function compactionOf(e: Row): { before: number | null; after: number | null; trigger: string | null; summary: string } {
  const trigger = typeof e.trigger === "string" ? e.trigger.trim().toLowerCase() : "";
  return { before: tokensOf(e.before), after: tokensOf(e.after), trigger: trigger || null, summary: typeof e.summary === "string" ? e.summary.trim() : "" };
}

/** How a thread's transcript is read: `legacyChannel`, whether it is a channel's or a contact's thread (`messageKind`). */
export type ReadOpts = { legacyChannel?: boolean };

/**
 * Whether a thread is a channel's or a contact's conversation (`ReadOpts.legacyChannel`): a channel began it, or it
 * is an assistant session with a contact who is not the owner (the hub's `Thread::contact_conversation`). The owner's
 * own assistant thread is not one: what it sent itself is a system row there too.
 */
export function isLegacyChannelThread(row: Row | null | undefined): boolean {
  if (!row) return false;
  const origin = row.origin as Row | null | undefined;
  if (origin?.kind === "channel") return true;
  const asst = row.assistant as Row | null | undefined;
  return typeof asst?.contact_id === "string" && asst.contact_id.length > 0 && asst.contact_tier !== "owner";
}

/**
 * Each transcript's turns as last read, by the very list of pieces they were read from: the engine hands the page a new
 * list with every change and never writes into one it gave, so the same list is the same transcript. A thread opened
 * again, or read by two parts of its pane, is read once. Gone with the list itself.
 */
const readOf = new WeakMap<Piece[], { thread: string | undefined; legacy: boolean; turns: Turn[] }>();

/** `read`, kept for the list of pieces it was read from. What it gives is shared: laid over (`keepTurns`), never written into. */
export function readKept(pieces: Piece[], threadId?: string, opts?: ReadOpts): Turn[] {
  const legacy = opts?.legacyChannel ?? false;
  const had = readOf.get(pieces);
  if (had && had.thread === threadId && had.legacy === legacy) return had.turns;
  const turns = read(pieces, threadId, opts);
  readOf.set(pieces, { thread: threadId, legacy, turns });
  return turns;
}

export function read(pieces: Piece[], threadId?: string, opts?: ReadOpts): Turn[] {
  const legacyChannel = opts?.legacyChannel ?? false;
  const out: Turn[] = [];
  // The earliest piece folded into a turn: kept on it as each piece is (`TurnSeq`).
  const stamp = (t: TurnSeq, p: Piece): void => {
    const at = p.first || p.seq;
    if (t.firstSeq === undefined || at < t.firstSeq) t.firstSeq = at;
  };
  // The part of a turn new blocks go to. A message that steers a running turn ends its part: what the turn says
  // after it is a new part, drawn after it, so the message keeps the place it was sent at.
  let turn: Ag | null = null;
  // The running turn, from its start to its end, and its newest part.
  let active: { harness: string | null; model: string | null } | null = null;
  let lastPart: Ag | null = null;
  // The message the next part follows: its key is read from it, which never changes (a part's first piece's seq does,
  // as its text streams and its action returns).
  let after: number | null = null;
  // An action's place in its turn, by its block: should a block come twice (a store that holds an older copy), the
  // newer piece takes the older one's place, in the part it was drawn in, so no key is drawn twice.
  let placed = new Map<string, Placed>();
  // A question's or a second opinion's place, by its block and by what it is, for the whole transcript (never reset at
  // a turn's start): the hub says a question or a consult again under the same block as it is answered, times out or
  // ends, often after its turn ended. The newer piece takes the card's place, in the part it was drawn in, so it is
  // never drawn twice and opens no turn of its own.
  const minds = new Map<string, { block: CardBlock; turn: Ag }>();
  // Every consult turn's block, in the order first drawn: linked to the consult's other turns once all are read.
  const consults: Array<Extract<Block, { kind: "consult" }>> = [];
  // A settled consult turn with no stamp of its own settled at its start and length, else when its piece was said.
  const settledAt = (b: CardBlock, at: number) => {
    if (b.kind === "consult" && b.state !== "running" && b.settledAt == null) b.settledAt = b.durationMs != null ? b.at + b.durationMs : at;
  };
  // An integration card, by the block of its call or entry: said again (the call returned), it changes in place.
  const cards = new Map<string, Extract<Block, { kind: "integration_suggest" | "integration_request" }>>();
  const sayAgain = (key: string, p: Piece, state: string, entry: Row | null): boolean => {
    const was = cards.get(key);
    if (!was) return false;
    Object.assign(was, { seq: p.seq, state, end: Math.max(was.end, p.at) }, was.kind === "integration_suggest" && entry ? { entry } : {});
    return true;
  };
  // A compaction's place, by its block, for the whole transcript: said again (its `after` came), it changes in place.
  const compactions = new Map<string, { block: Extract<Block, { kind: "compaction" }>; turn: Ag }>();
  // Every suggestion card, a direct `integration_suggest` call's and an entry the hub wrote, with its turn: paired once
  // all are read (`pairSuggestions`), whatever order they came in, so a direct call draws one card, not two.
  const suggests: SuggestSeen[] = [];
  // A Code Mode script's calls of `integration_request_access` (Integrations 8.2): a request card for each, after the
  // script's run as a direct call's card stands, so `placeRequests` holds each request where the script asked for it.
  // Keyed `i<block>`, then `i<block>.2` on: said again with more calls, only the new ones are added.
  const requestsInside = (item: WorkItem, work: Extract<Block, { kind: "work" }>, t: Ag, block: string, p: Piece) => {
    if (!isCodeModeCall(item.toolId, item)) return;
    const want = callsInsideCount(item, "integration_request_access");
    const base = `i${block.slice(1)}`;
    let at = t.blocks.indexOf(work);
    for (let n = 1; n <= want; n++) {
      const key = n === 1 ? base : `${base}.${n}`;
      const was = cards.get(key);
      if (was) {
        Object.assign(was, { seq: p.seq, state: item.state ?? "", end: Math.max(was.end, p.at) });
        at = Math.max(at, t.blocks.indexOf(was));
        continue;
      }
      const made: Extract<Block, { kind: "integration_request" }> = { kind: "integration_request", key, seq: p.seq, state: item.state ?? "", at: item.at, end: p.at };
      // Right after the run (and the cards already after it): a run still growing keeps its card after it.
      t.blocks.splice(at < 0 ? t.blocks.length : at + 1, 0, made);
      at = t.blocks.indexOf(made);
      cards.set(key, made);
    }
  };
  const lastBlock = () => (turn ? turn.blocks[turn.blocks.length - 1] : undefined);
  // Words and thoughts: a joined piece says only when its first words came (`at`, as the hub joins it too), so they
  // end where the next piece of the thread begins. Both ways a thread is loaded know that, so a run reads the same.
  // Set from inside `flow`, which control flow does not follow: typed by a cast so the loop below sees it can be set.
  let flowing = null as { key: string; end: (at: number) => void } | null;
  const flow = (key: string, end: (at: number) => void) => (flowing = { key, end });
  // `at`: when the piece moves its part's end to, the time its header shows.
  const agent = (p: Piece, at = p.at) => {
    if (!turn) {
      // Keyed by the message it follows, else by its first piece's block, never that piece's seq: a card said again
      // takes its old piece's place with a new seq, and the part must keep its key (its article, its measured height).
      // A block's own letter (`i`), apart from a started turn's `t${seq}`: a node counts seqs and blocks apart, so
      // the same number may name both, and two parts sharing a key would never settle their measured heights.
      const key = after !== null ? `s${after}` : p.block ? `i${p.block}` : `t${p.first || p.seq}`;
      turn = { kind: "ag", key, head: lastPart?.head ?? key, harness: active?.harness ?? null, model: active?.model ?? null, at: startOf(p), end: at, blocks: [], live: !!active, how: null, error: null, ended: null, sentSeq: null };
      out.push(turn);
      lastPart = turn;
      after = null;
    }
    turn.end = Math.max(turn.end, at);
    stamp(turn, p);
    return turn;
  };
  // A session begun again in place, said once at the start of the turn it began (a note said again keeps its place).
  // Drawn before that turn and before the messages it took, so it reads: the reply before, the divider, what brought
  // the new session on, its reply. Said after the turn already drew something (a session begun mid-turn), it ends the
  // part there: what follows is drawn after it, as after a steer.
  const dividers = new Map<string, Extract<Turn, { kind: "divider" }>>();
  const divide = (p: Piece, key: string, label: DividerLabel, detail: string) => {
    const was = dividers.get(key);
    if (was) {
      Object.assign(was, { label, detail });
      stamp(was, p);
      return;
    }
    const made: Extract<Turn, { kind: "divider" }> = { kind: "divider", key, label, detail, at: startOf(p) };
    stamp(made, p);
    dividers.set(key, made);
    seam(p, made);
  };
  // A handoff, by its generation where the hub said one (else its block): said again as it settles, it changes in
  // place, under its first key, where it was first drawn.
  const handoffs = new Map<string, HandoffTurn>();
  const handOff = (p: Piece, e: Row, block: string) => {
    const facts = handoffOf(e);
    const id = facts.generation !== null ? `g${facts.generation}` : block;
    const was = handoffs.get(id) ?? handoffs.get(block);
    if (was) {
      Object.assign(was, facts, { seq: p.seq, end: Math.max(was.end, p.at) });
      stamp(was, p);
      handoffs.set(id, was);
      handoffs.set(block, was);
      return;
    }
    const made: HandoffTurn = { kind: "handoff", key: `h${block.slice(1)}`, seq: p.seq, at: startOf(p), end: p.at, ...facts };
    stamp(made, p);
    handoffs.set(id, made);
    handoffs.set(block, made);
    seam(p, made);
  };
  // A seam (a divider, a handoff) stands before the turn it began and the messages it took. Said after that turn
  // already drew something, it ends the part there: what follows is drawn after it, as after a steer.
  const seam = (p: Piece, made: Extract<Turn, { kind: "divider" | "handoff" }>) => {
    const open = turn as Ag | null;
    if (open && open.blocks.length > 0) {
      out.push(made);
      open.live = false;
      turn = null;
      after = p.seq;
      return;
    }
    let at = open && out[out.length - 1] === open ? out.length - 1 : out.length;
    while (at > 0 && isMessageTurn(out[at - 1]!)) at--;
    out.splice(at, 0, made);
  };
  for (const p of pieces) {
    // Words taken back are gone from the run already; the piece that says so draws nothing, and moves no end: a run
    // read live (where it follows the words it took) and one read afresh (where it stands in their place) read the same.
    if (p.retract) continue;
    const mark = p.turn as Row | undefined;
    if (flowing && (mark || p.ask || flowing.key !== `b${p.block || p.first || p.seq}`)) {
      flowing.end(startOf(p));
      flowing = null;
    }
    if (mark?.mark === "started") {
      // A turn that began and said nothing before the next began (a version that shows the start of a turn whose
      // message was edited, then the turn the edit ran): no header of its own, empty.
      const open = turn as Ag | null;
      if (open && open.live && open.blocks.length === 0 && out[out.length - 1] === open) out.pop();
      // Popped first: the settling below marks every part of the turn before it not live, which would hide an empty
      // one. A popped part is out of `out`, so the settling never reaches it; the other parts of its turn, if a steer
      // split it, are still settled by their shared head.
      // A turn before it that never said it ended (its node lost, its end never kept) is over now all the same: what
      // it left running is settled, and no part of it is drawn as live.
      if (lastPart) {
        const head = lastPart.head;
        // As the node closes what a turn left open when it cannot say it completed (`entries.rs` `end_turn`): failed.
        settleTurn(out, head, "failed", "lost");
        for (let i = out.length - 1; i >= 0; i--) {
          const t = out[i]!;
          if (t.kind !== "ag" || t.head !== head) continue;
          t.live = false;
          if (t.key === head) break;
        }
      }
      placed = new Map();
      active = { harness: s(mark.harness) || null, model: s(mark.model) || null };
      const key = `t${p.seq}`;
      turn = { kind: "ag", key, head: key, harness: active.harness, model: active.model, at: p.at, end: p.at, blocks: [], live: true, how: null, error: null, ended: null, sentSeq: null, firstSeq: p.first || p.seq };
      out.push(turn);
      lastPart = turn;
      after = null;
      continue;
    }
    if (mark?.mark === "ended") {
      // A turn that ended with nothing said after a steer ends its last part, which keeps the end it had.
      const closing = turn ?? lastPart;
      if (closing) {
        stamp(closing, p);
        closing.live = false;
        // The outcome says how it went (always on the wire); `how` says only how it ended, and is not read here: the one
        // end with `how: "failed"` and another outcome is a lost turn (interrupted), never a failure notice.
        closing.how = s(mark.outcome) || null;
        closing.error = s(mark.error).trim() || null;
        closing.ended = p.seq;
        closing.sentSeq = typeof p.sent_seq === "number" && Number.isFinite(p.sent_seq) ? p.sent_seq : null;
        if (turn) turn.end = p.at;
        // What it left running, in every part of it (a steer's too), ends with it: no spinner outlives its turn. As the
        // node closes them (`entries.rs` `end_turn`): done only for a turn that completed, failed otherwise. A subagent
        // whose call still runs works on in the background: the node would have closed it otherwise.
        settleTurn(out, closing.head, closing.how === "completed" ? "done" : "failed", "ended");
      }
      turn = null;
      lastPart = null;
      active = null;
      after = null;
      continue;
    }
    if (p.ask && !p.entry) {
      agent(p).blocks.push({ kind: "ask", key: `a${p.seq}`, ask: s(p.ask.id), at: startOf(p), end: p.at });
      continue;
    }
    const e = p.entry;
    if (!e) continue;
    const block = `b${p.block || p.first || p.seq}`;
    switch (e.kind) {
      case "message": {
        const from = (e.from as Row) ?? null;
        const rawText = s(e.text);
        // The hub's own and another agent's are drawn inline, where they came, as the member's are: a steer's place.
        const { kind, summary } = classify(from, e.via, threadId, rawText, legacyChannel);
        // Whether `thread.send_attached` wrote it, as the hub says (#44299 N6); none from an older hub.
        const attached = typeof e.attached === "boolean" ? { attached: e.attached } : {};
        // Its words alone: file descriptors a node once wrote after them, for its agent, are never drawn (nor matched);
        // the files they named are chips beside the words, as the files its entry keeps are. Only where it may carry a
        // block (`mayCarryAttached`, #44299 N1): in one a channel brought in, or a contact's, they are its sender's
        // words, drawn as written, and its files are those its entry keeps alone.
        const split = mayCarryAttached({ via: e.via, from, kind, ...attached }) ? splitDescriptors(rawText) : { text: rawText, files: [] };
        const files = filesOf(e.files, split.files);
        const mentions = Array.isArray(e.mentions) ? (e.mentions as Row[]) : [];
        const more = { ...(files.length ? { files } : {}), ...attached };
        let me: Turn;
        if (kind === "sys") me = { kind: "sys", key: `y${p.seq}`, summary: summary ?? systemSummary(from?.summary, split.text), text: split.text, at: startOf(p), from, ...more, ...(mentions.length ? { mentions } : {}) };
        else if (kind === "agent") me = { kind: "agent", key: `t${p.seq}`, senderThread: s(from?.thread), text: split.text, at: startOf(p), from, mentions, ...more };
        else {
          const mine: Extract<Turn, { kind: "me" }> = { kind: "me", key: `m${p.seq}`, text: split.text, at: startOf(p), from, mentions, ...more };
          if (typeof e.via === "string" && e.via) mine.via = e.via;
          if (e.in_app === true) mine.in_app = true;
          const sender = senderOf(e);
          if (sender.via_from) mine.via_from = sender.via_from;
          if (sender.sender_name) mine.sender_name = sender.sender_name;
          me = mine;
        }
        stamp(me, p);
        const open = turn as Ag | null;
        // A message the turn opened with, or one that steered it before it said anything, is drawn before its header.
        if (open && open.blocks.length === 0 && out[out.length - 1] === open) out.splice(out.length - 1, 0, me);
        else {
          out.push(me);
          // Mid-turn: the part so far ends here, and what follows is drawn after the message. Until it comes, the
          // part above it draws nothing as live.
          if (open) {
            open.live = false;
            turn = null;
            after = p.seq;
          } else if (active) after = p.seq;
        }
        break;
      }
      case "text": {
        const t = agent(p);
        const last = lastBlock();
        let words = last?.kind === "text" && last.key === block ? last : null;
        if (words) {
          words.text += s(e.text);
          words.open = !!p.open;
          words.end = Math.max(words.end, p.at);
        } else t.blocks.push((words = { kind: "text", key: block, text: s(e.text), open: !!p.open, at: startOf(p), end: p.at }));
        const said = words;
        flow(block, (at) => void (said.end = Math.max(said.end, at)));
        break;
      }
      case "thinking":
      case "action": {
        // A subagent stands on its own line, live from its start: never folded into a run of work.
        const run = e.kind === "action" ? subagentOf(e) : null;
        const was = e.kind === "action" ? placed.get(block) : undefined;
        // Said again: in its place, in the part it was drawn in, even one a steer has ended since.
        // It keeps when it started, from its first copy or the run's (`firstAt`), and moves its end on.
        if (run && was && "agent" in was) {
          const at = Math.min(was.agent.at, startOf(p));
          const end = Math.max(was.agent.end, p.at);
          Object.assign(was.agent, { item: { kind: "action", text: s(e.label), state: s(e.state), seq: p.seq, key: block, at, end, ...actionMeta(e) }, run, at, end });
          was.turn.end = Math.max(was.turn.end, p.at);
          stamp(was.turn, p);
          break;
        }
        if (!run && was && "item" in was) {
          sayAgain(`i${block.slice(1)}`, p, s(e.state), null);
          // What the node says of it now stands alone: a field it no longer says is gone.
          for (const k of ACTION_FACTS) delete was.item[k];
          Object.assign(was.item, { text: s(e.label), state: s(e.state), seq: p.seq, at: Math.min(was.item.at, startOf(p)), end: Math.max(was.item.end, p.at), ...actionMeta(e) });
          // A script that has called for an integration's access since: its cards, after its run, as a direct call's.
          requestsInside(was.item, was.work, was.turn, block, p);
          was.work.from = Math.min(was.work.from, startOf(p));
          was.work.to = Math.max(was.work.to, p.at);
          was.work.open = was.work.items.some((i) => i.kind === "action" && i.state === "running");
          was.turn.end = Math.max(was.turn.end, p.at);
          stamp(was.turn, p);
          break;
        }
        const t = agent(p);
        if (run) {
          const item: WorkItem = { kind: "action", text: s(e.label), state: s(e.state), seq: p.seq, key: block, at: startOf(p), end: p.at, ...actionMeta(e) };
          const agent: Extract<Block, { kind: "agent" }> = { kind: "agent", key: `g${block.slice(1)}`, item, run, at: item.at, end: item.end };
          t.blocks.push(agent);
          placed.set(block, { agent, turn: t });
          break;
        }
        let last = lastBlock();
        if (last?.kind !== "work") {
          // Keyed by its first piece's block, not its seq: a running action's piece is replaced as it returns.
          last = { kind: "work", key: `w${p.block || p.seq}`, items: [], from: startOf(p), to: p.at, open: false };
          t.blocks.push(last);
        }
        const item = last.items[last.items.length - 1];
        if (e.kind === "thinking") {
          let thought = item?.kind === "thought" && item.key === block ? item : null;
          if (thought) {
            thought.text += s(e.text);
            thought.end = Math.max(thought.end, p.at);
          } else last.items.push((thought = { kind: "thought", text: s(e.text), key: block, at: startOf(p), end: p.at }));
          const run = last;
          const mine = thought;
          // The turn keeps its own end (a part a steer ended keeps the end it had): only the thought and its run move.
          flow(block, (at) => {
            mine.end = Math.max(mine.end, at);
            run.to = Math.max(run.to, at);
          });
        } else {
          const item: WorkItem = { kind: "action", text: s(e.label), state: s(e.state), seq: p.seq, key: block, at: startOf(p), end: p.at, ...actionMeta(e) };
          last.items.push(item);
          placed.set(block, { item, work: last, turn: t });
          // An integration tool's call stays in its run of work, and its card stands after it, where the agent asked.
          const kind = e.kind === "action" ? integrationCardOf(s(e.label), s(e.tool_id) || undefined) : null;
          if (kind) {
            const at = { key: `i${block.slice(1)}`, seq: p.seq, state: s(e.state), at: startOf(p), end: p.at };
            const made: Extract<Block, { kind: "integration_suggest" | "integration_request" }> = kind === "integration_suggest" ? { kind, ...at, entry: null } : { kind, ...at };
            t.blocks.push(made);
            cards.set(made.key, made);
            if (made.kind === "integration_suggest") suggests.push({ card: made, turn: t, direct: true });
          }
          // A Code Mode script that asked for an integration's access inside: its card where the script stands.
          requestsInside(item, last, t, block, p);
        }
        last.from = Math.min(last.from, startOf(p));
        last.to = Math.max(last.to, p.at);
        last.open = !!p.open || (e.kind === "action" && e.state === "running");
        break;
      }
      case "helper":
        agent(p).blocks.push({ kind: "helper", key: block, thread: s(e.thread), state: s(e.state), at: startOf(p), end: p.at });
        break;
      case "ask":
        agent(p).blocks.push({ kind: "ask", key: block, ask: s(e.ask), at: startOf(p), end: p.at });
        break;
      case "changes":
        agent(p).blocks.push({ kind: "changes", key: block, summary: s(e.summary), point: s(e.restore_point), at: startOf(p), end: p.at });
        break;
      case "peer_ask":
      case "peer_answer":
      case "consult": {
        const at = startOf(p);
        const card = e.kind === "peer_ask" ? parsePeerAsk(e, block, at) : e.kind === "peer_answer" ? parsePeerAnswer(e, block, at) : parseConsult(e, block, at);
        if (!card) break;
        const id = cardId(card);
        // Its block first; else, said under another block, the same question (from the same end), late answer or consult.
        const byBlock = minds.get(block);
        const was = byBlock && cardId(byBlock.block) === id ? byBlock : minds.get(id);
        if (was) {
          // Said again: in its place, under its first key; when it was asked stays as first said unless the entry
          // stamps it (a piece re-said is stamped with when it changed). It last moved with this piece.
          const kept = was.block;
          const first = stamped(e) ? card.at : Math.min(kept.at, card.at);
          Object.assign(kept, card, { key: kept.key, at: first, end: Math.max(kept.end, p.at) });
          settledAt(kept, p.at);
          minds.set(block, was);
          minds.set(id, was);
          // A card that moves while its turn still runs moves that turn's end; one of a turn that ended long ago does not.
          if (was.turn.live) was.turn.end = Math.max(was.turn.end, p.at);
          stamp(was.turn, p);
          break;
        }
        const t = agent(p);
        const made = { ...card, end: p.at } as CardBlock;
        settledAt(made, p.at);
        t.blocks.push(made);
        const place = { block: made, turn: t };
        minds.set(block, place);
        minds.set(id, place);
        if (made.kind === "consult") consults.push(made);
        break;
      }
      // An integration suggestion the hub wrote as an entry of its own (Integrations 8.1): its card, said again in place.
      case "integration_suggest": {
        if (sayAgain(block, p, "done", e)) break;
        // Its own card for now: one a direct call of its turn drew takes it in once all is read (`pairSuggestions`).
        const made: Extract<Block, { kind: "integration_suggest" }> = { kind: "integration_suggest", key: block, seq: p.seq, state: "done", entry: e, at: startOf(p), end: p.at };
        const t = agent(p);
        t.blocks.push(made);
        cards.set(block, made);
        suggests.push({ card: made, turn: t, direct: false });
        break;
      }
      case "compaction": {
        const said = compactionOf(e);
        const was = compactions.get(block);
        if (was) {
          // Said again: in its place, under its key; what it says now wins where it says it, what it left out stays.
          const kept = was.block;
          kept.at = Math.min(kept.at, startOf(p));
          kept.end = Math.max(kept.end, p.at);
          if (said.before !== null) kept.before = said.before;
          if (said.after !== null) kept.after = said.after;
          if (said.trigger !== null) kept.trigger = said.trigger;
          if (said.summary) kept.summary = said.summary;
          stamp(was.turn, p);
          break;
        }
        // It happened when it was first said: its `after`, often said a turn later, never moves its part's end, whether
        // it comes as a second piece (above) or already joined to the first (`firstAt`).
        const t = agent(p, startOf(p));
        const made: Extract<Block, { kind: "compaction" }> = { kind: "compaction", key: block, ...said, at: startOf(p), end: p.at };
        t.blocks.push(made);
        compactions.set(block, { block: made, turn: t });
        break;
      }
      case "handoff":
        handOff(p, e, block);
        break;
      // pill.dev's own word at a turn's start (a new session replaced a stalled or lost one), never the agent's reply.
      case "note": {
        const text = s(e.text).trim();
        const label = dividerOf(e);
        if (label) {
          divide(p, `d${block.slice(1)}`, label, text);
          break;
        }
        if (text) agent(p).blocks.push({ kind: "note", key: block, text, at: startOf(p), end: p.at });
        break;
      }
      default:
        break;
    }
  }
  linkConsultTurns(consults);
  pairSuggestions(suggests);
  expandCodeModeWork(out);
  return out;
}

/**
 * Each Code Mode script that traced its calls, drawn as those calls: one action each, as the person would have seen
 * them called one by one (its kind, its tool, its integration's icon, what it made), never one "Ran a script" line.
 * Run once all is read, so a turn already settled settles its script's calls with it. A script with no trace (none
 * said, or kept back) stays one line, its source behind it. Steps past those its entry keeps are one counted line
 * ("+8 more steps"), and the pictures it showed itself one line that draws them. A script that failed with no call of
 * its own failing ends with one failed line of its own ("Ran code", tagged Failed), so an error outside its calls is
 * never hidden.
 */
export function expandCodeModeWork(turns: readonly Turn[]): void {
  for (const t of turns) {
    if (t.kind !== "ag") continue;
    for (const b of t.blocks) {
      if (b.kind !== "work" || !b.items.some(isTracedScript)) continue;
      b.items = b.items.flatMap((item) => (isTracedScript(item) ? scriptSteps(item) : [item]));
    }
  }
}

const isTracedScript = (item: WorkItem): boolean => item.kind === "action" && !!item.innerCalls?.length && isCodeModeCall(item.toolId, item);

/** A traced script's calls, as actions. */
function scriptSteps(item: WorkItem): WorkItem[] {
  const running = item.state === "running";
  const failed = item.state === "failed";
  const calls = item.innerCalls ?? [];
  const made = madeBySteps(calls, item.createdEntities);
  const out = calls.map((st, i): WorkItem => {
    const state = st.ok === false ? "failed" : st.ok === true ? "done" : running ? "running" : failed ? "failed" : "done";
    const at = st.startedAt ?? item.at;
    const end = st.durationMs !== undefined ? at + st.durationMs : state === "running" ? item.end : at;
    const step: WorkItem = {
      kind: "action",
      text: state === "running" ? st.label : settleProgressiveLabel(st.label),
      state,
      key: `${item.key}~s~${st.id}`,
      at,
      end,
      codeModeStepId: st.id,
    };
    if (item.seq !== undefined) step.seq = item.seq;
    if (running || failed) step.scriptState = running ? "running" : "failed";
    if (st.images?.length) step.images = [...st.images];
    if (st.toolId) step.toolId = st.toolId;
    if (st.category) step.category = st.category;
    if (st.visibility) step.visibility = st.visibility;
    if (st.integration) step.integration = st.integration;
    if (st.rowHint) step.rowHint = st.rowHint;
    if (st.path) step.stepPath = st.path;
    const ids = st.createdEntities?.length ? st.createdEntities : made[i];
    if (ids?.length) step.createdEntities = [...ids];
    return step;
  });
  // A line of the script's own, not a call's: opened, it shows the script.
  const own = (key: string, text: string, state: string, category: ActionCategory): WorkItem => {
    const line: WorkItem = { kind: "action", text, state, key: `${item.key}~${key}`, at: item.at, end: item.end, category };
    if (item.seq !== undefined) line.seq = item.seq;
    if (item.toolId) line.toolId = item.toolId;
    return line;
  };
  // Unless its last call failed already: a call it caught failing, then later calls and a throw, still say the script's.
  const saidFailed = !item.innerPast && out.at(-1)?.state === "failed";
  // Its pictures, as they stand while it runs: before the counted line, which is the live end then.
  if (item.images?.length) {
    const pics: WorkItem = { ...own("pics", item.images.length === 1 ? "Showed a picture" : `Showed ${item.images.length} pictures`, "done", "media"), images: [...item.images], more: 0 };
    if (running || failed) pics.scriptState = running ? "running" : "failed";
    out.push(pics);
  }
  // Counted, never dropped in silence. It runs while the script does: the newest steps are among these.
  if (item.innerPast) {
    const more: WorkItem = { kind: "action", text: moreStepsWords(item.innerPast), state: running ? "running" : "done", key: `${item.key}~more`, at: item.at, end: item.end, category: "other", more: item.innerPast };
    if (item.innerTools?.length) more.past = { tools: item.innerTools, settled: running ? item.innerPast - 1 : item.innerPast + 1 };
    out.push(more);
  }
  if (failed && !saidFailed) out.push(own("err", "Ran code", "failed", "run"));
  return out;
}

/** A script's steps past those its entry keeps, as their one line says them. */
export const moreStepsWords = (n: number): string => (n === 1 ? "+1 more step" : `+${n} more steps`);

/**
 * What a call of a script's, or the line of the pictures it showed, reads its detail again on besides its own state:
 * the script's piece (`seq`), and only once the script closed. While it runs its detail holds none of its calls and
 * nothing it returned, so a piece that streams in is never a reason to read it (Review 2c N3, M3). "" for any other
 * action.
 */
export const stepReadOn = (item: Pick<WorkItem, "codeModeStepId" | "more" | "scriptState" | "seq">): string =>
  (item.codeModeStepId || item.more !== undefined) && item.scriptState !== "running" ? String(item.seq ?? "") : "";

/**
 * What each call made, where the steps do not say it themselves (a transcript from before they did): the script's
 * `created_entities` handed to its creating calls by kind, and only where that is unambiguous (one such call for the
 * kind, or as many ids as calls, in order). A call that failed, or that creates nothing, gets none.
 */
function madeBySteps(calls: readonly CodeModeStep[], ids: readonly string[] | undefined): Array<string[] | undefined> {
  const out: Array<string[] | undefined> = calls.map(() => undefined);
  if (!ids?.length || calls.some((c) => c.createdEntities?.length)) return out;
  const byKind = new Map<string, string[]>();
  for (const id of ids) {
    const kind = kindOfId(id);
    if (kind) byKind.set(kind, [...(byKind.get(kind) ?? []), id]);
  }
  for (const [kind, got] of byKind) {
    const makers = calls.flatMap((c, i) => {
      const tool = c.ok === false ? null : creatingTool("", c.toolId);
      return tool && (madeKinds(tool) as readonly string[]).includes(kind) ? [i] : [];
    });
    if (makers.length === 1) (out[makers[0]!] ??= []).push(...got);
    else if (makers.length > 1 && makers.length === got.length) makers.forEach((i, n) => (out[i] ??= []).push(got[n]!));
  }
  return out;
}

/**
 * The detail of one call a Code Mode script made (`codeModeStepId`), from the script's own: what that call was given,
 * and what it returned or why it failed, so its opened line reads as any action's. Undefined while the script's is
 * unread; a call the trace no longer holds keeps only its file.
 */
export function stepDetailOf(detail: ActionDetail | null | undefined, step: Pick<WorkItem, "codeModeStepId" | "stepPath" | "toolId" | "scriptState">): ActionDetail | null | undefined {
  if (!detail || !step.codeModeStepId) return detail;
  const call = readCodeModeCalls(detail.code_mode_calls).find((c) => c.id === step.codeModeStepId);
  // A call that failed with no word of its own, or only that its script ended first (a timeout, a throw mid-call): the
  // script's own error, so why it ended is never hidden (Review 2 P2-2). Only where the script failed: what one that
  // ended well returned is no reason (a call it never waited for). What the call itself kept comes first.
  const scriptError = () => (step.scriptState === "failed" && stripScriptWrapper(s(detail.output)).trim()) || null;
  const failedQuietly = !!call && call.ok === false && !call.output && unsettledError(call.error);
  const out: ActionDetail = { output: call ? (failedQuietly ? (scriptError() ?? (call.error ? say("thread.note.fail.stoppedFirst") : null)) : ((unsettledError(call.error) ? undefined : call.error) ?? call.output ?? null)) : null };
  const tool = call?.toolId || step.toolId || detail.tool;
  if (tool) out.tool = tool;
  const input = call?.input ?? (step.stepPath ? { path: step.stepPath } : undefined);
  if (input !== undefined) out.input = input;
  if (detail.closed_by_node !== undefined) out.closed_by_node = detail.closed_by_node;
  return out;
}

type SuggestCard = Extract<Block, { kind: "integration_suggest" }>;
/** A suggestion card as `read` drew it: its turn, and whether a direct call drew it (else an entry the hub wrote). */
type SuggestSeen = { card: SuggestCard; turn: Ag; direct: boolean };

/** How far a hub's suggestion entry may stand outside a direct call's span and still be that call's (two clocks). */
export const SUGGEST_SLACK_MS = 5_000;

/**
 * Each suggestion entry the hub wrote, folded into the direct `integration_suggest` call of its turn it was written for:
 * the call's card takes the entry (its key, so what the member did on it holds across loads) and the entry's own card
 * goes. Whatever order they came in: an entry may land before its call's start piece. A call is the entry's only where
 * the entry stands in its span (running, or before its end), widened by SUGGEST_SLACK_MS; of those, the one whose span
 * holds it, else the nearest, the earliest on a tie. A call that failed, or that found nothing and wrote no entry, is
 * never given another call's entry; an entry no direct call stands near (a script's) keeps its own card.
 */
function pairSuggestions(all: readonly SuggestSeen[]): void {
  const taken = new Set<SuggestCard>();
  for (const en of all) {
    if (en.direct) continue;
    const e = en.card;
    let best: SuggestCard | null = null;
    let bestGap = Infinity;
    for (const d of all) {
      const c = d.card;
      if (!d.direct || taken.has(c) || d.turn.head !== en.turn.head || c.state === "failed") continue;
      const running = c.state === "running";
      if (e.at < c.at - SUGGEST_SLACK_MS || (!running && e.at > c.end + SUGGEST_SLACK_MS)) continue;
      const gap = e.at < c.at ? c.at - e.at : running || e.at <= c.end ? 0 : e.at - c.end;
      if (gap < bestGap) (best = c), (bestGap = gap);
    }
    if (!best) continue;
    taken.add(best);
    best.entry = e.entry;
    best.end = Math.max(best.end, e.end);
    const at = en.turn.blocks.indexOf(e);
    if (at >= 0) en.turn.blocks.splice(at, 1);
  }
}

/**
 * A consult's turns, linked: a follow-up holds its earlier turns (oldest first, as they stand) for its disclosure, and
 * a turn a later one follows is superseded, so its warm session (now the later turn's) is never said on it.
 */
export function linkConsultTurns(blocks: Array<ConsultBlock & { end?: number }>): void {
  const by = new Map<string, Array<ConsultBlock & { end?: number }>>();
  for (const b of blocks) {
    const all = by.get(b.consultId);
    if (all) all.push(b);
    else by.set(b.consultId, [b]);
  }
  for (const all of by.values()) {
    all.sort((a, b) => a.turn - b.turn);
    const last = Math.max(...all.map((b) => b.turn));
    for (const b of all) {
      const earlier = all.filter((t) => t.turn < b.turn);
      if (b.turn < last) b.superseded = true;
      else delete b.superseded;
      if (earlier.length) b.history = earlier.map((t) => ({ turn: t.turn, at: t.at, end: t.end ?? null, question: t.question, state: t.state, answer: t.answer, error: t.error, durationMs: t.durationMs, blocking: t.blocking }));
      else delete b.history;
    }
  }
}

/**
 * The models the member's messages before a turn tagged: a turn on one of them is that guest's, not the thread's own.
 * Read before the turn's first part, so a part after a steer that tags no one stays the guest's; every message drawn
 * together there counts, as a steer sent before the turn said anything is drawn beside the message it opened with.
 */
export function taggedModels(turns: Turn[], turn: Turn): Set<string> {
  const head = turn.kind === "ag" ? turns.findIndex((t) => t.key === turn.head) : -1;
  const tagged = new Set<string>();
  let found = false;
  for (let i = (head >= 0 ? head : turns.indexOf(turn)) - 1; i >= 0; i--) {
    const t = turns[i]!;
    // The hub's and another agent's messages bring a turn on as the member's do: they count, tagging no one or whom
    // their own tags name.
    if (t.kind === "ag") {
      if (found) break;
      continue;
    }
    // A session divider or a handoff brings no turn on and tags no one.
    if (isSeam(t)) continue;
    found = true;
    if (t.kind === "sys") continue;
    for (const x of t.mentions) if (x.kind === "model") tagged.add(s(x.model).toLowerCase());
  }
  return tagged;
}

/**
 * The one line a folded run of work shows: what its visible actions did, by kind ("Read 4 files, edited 2 files, ran
 * tests"; `summarizeWork`), "Thought" for thoughts alone, "N internal steps" for plumbing alone. `failed` counts the
 * failed actions for a caller: the line never says one.
 */
export function summary(items: WorkItem[]): { line: string; failed: number } {
  const { line, failed } = summarizeWork(items);
  return { line, failed };
}

/** A run's last line worth showing: its plumbing (`visibility: "internal"`) passed over. */
function lastVisible(items: readonly WorkItem[]): WorkItem | undefined {
  for (let i = items.length - 1; i >= 0; i--) if (!isInternalAction(items[i])) return items[i];
  return undefined;
}

/**
 * The live end of a running turn: its last run of work's last line while it is still being written (a thought that
 * streams, an action that runs). The Live strip draws it; the run's list, once opened, draws every line before it, so
 * each line is drawn once, from its start to the turn's end.
 */
export function liveEnd(turn: Extract<Turn, { kind: "ag" }> | undefined): { block: string; item: string } | null {
  if (!turn?.live) return null;
  const last = lastActive(turn);
  if (last?.kind !== "work") return null;
  // Plumbing is never the live end: the line before it is, or none (the strip then says it thinks).
  const item = lastVisible(last.items);
  if (!item) return null;
  if (item.kind === "thought" || item.state === "running") return { block: last.key, item: item.key };
  return null;
}

/** A quiet line of the flow (a background line, a discussion's line, an integration's card): never what a turn is doing now. */
export const isFlowLine = (b: Block | undefined): boolean => b?.kind === "background" || b?.kind === "discussion" || b?.kind === "integration_suggest" || b?.kind === "integration_request";

/**
 * A turn's last block that says what it does: its quiet lines after it (a tool call started in the background, a
 * discussion opened) are passed over, so the live end, the pal and the Desk read the run of work or the sub-agent that
 * runs, never a line laid beside it.
 */
export function lastActive(turn: Pick<Extract<Turn, { kind: "ag" }>, "blocks"> | null | undefined): Block | undefined {
  const blocks = turn?.blocks ?? [];
  for (let i = blocks.length - 1; i >= 0; i--) if (!isFlowLine(blocks[i])) return blocks[i];
  return undefined;
}

/**
 * What still runs in a part a message ended mid-turn, with nothing of the turn after that message yet (a steer the node
 * holds for the action in progress sits right under it): the newest action still running, or a subagent still at
 * work. The part is not live (its work stays drawn whole above the message), so its live end is read from here
 * instead, until the action returns or the turn goes on in a part after the message. None for a live part (its own
 * live end stands), one its turn's end ended, or one where nothing runs: what was thought is never shown again.
 */
export function runningAbove(turn: Extract<Turn, { kind: "ag" }> | undefined): { kind: "action"; item: WorkItem } | { kind: "agent"; item: WorkItem } | null {
  if (!turn || turn.live || turn.how) return null;
  for (let i = turn.blocks.length - 1; i >= 0; i--) {
    const b = turn.blocks[i]!;
    if (b.kind === "agent" && b.item.state === "running") return { kind: "agent", item: b.item };
    if (b.kind !== "work") continue;
    for (let j = b.items.length - 1; j >= 0; j--) {
      const item = b.items[j]!;
      if (item.kind === "action" && item.state === "running" && !isInternalAction(item)) return { kind: "action", item };
    }
  }
  return null;
}

/** What kind of step of a harness subagent a trace item is. */
export type SubagentTraceKind = "prompt" | "thinking" | "tool_call" | "tool_result" | "reply" | "error" | "done";

/**
 * One step of what a harness subagent did, as the node kept it beside its call: what it was asked, thought, called
 * and was given back, said, and how it ended. `subagentId` names the nested subagent it is of (absent: the call's own).
 */
export interface SubagentTraceItem {
  subagentId?: string | null;
  at?: number;
  kind: SubagentTraceKind;
  /** A call's id: a result names the call it answers. */
  callId?: string | null;
  label?: string | null;
  tool?: string | null;
  text?: string | null;
  input?: unknown;
  isError?: boolean;
  status?: string | null;
  /** A call's kind and whether it is plumbing, when the node said so (AN-2). */
  category?: string | null;
  visibility?: string | null;
  /** The integration a call used, when the node said so: its icon. */
  integration?: string | null;
}

/** What an action was given and returned, as the hub keeps it beside the transcript. */
export interface ActionDetail {
  tool?: string;
  input?: unknown;
  output?: string | null;
  exit_code?: number | null;
  closed_by_node?: boolean;
  /** Everything a harness subagent under the call did, oldest first, put together by the hub. */
  subagent_trace?: SubagentTraceItem[];
  /** It did more than is kept: the trace stops short. */
  subagent_trace_truncated?: boolean;
  /** A Code Mode script's calls, each with what it was given and returned (codeMode.ts `readCodeModeCalls` reads it). */
  code_mode_calls?: CodeModeCall[];
}

/** One row of a subagent's timeline: a step, a call with its result beside it, or words. */
export type TraceRow =
  | { kind: "prompt" | "thinking" | "reply" | "error"; key: string; text: string; at: number }
  | { kind: "call"; key: string; callId: string | null; label: string; tool: string; input: unknown; result: SubagentTraceItem | null; at: number; category?: ActionCategory; visibility?: ActionVisibility; integration?: string }
  | { kind: "result"; key: string; item: SubagentTraceItem; at: number }
  | { kind: "done"; key: string; status: string; failed: boolean; text: string; at: number };

const KINDS = new Set<SubagentTraceKind>(["prompt", "thinking", "tool_call", "tool_result", "reply", "error", "done"]);

/** A trace as the hub sent it, read defensively: anything that is not a step is passed over. */
export function readTrace(raw: unknown): SubagentTraceItem[] {
  if (!Array.isArray(raw)) return [];
  const out: SubagentTraceItem[] = [];
  for (const r of raw) {
    if (!r || typeof r !== "object" || Array.isArray(r)) continue;
    const item = r as Record<string, unknown>;
    if (!KINDS.has(item.kind as SubagentTraceKind)) continue;
    out.push(item as unknown as SubagentTraceItem);
  }
  return out;
}

/**
 * The timeline of one subagent (`target`: its id; null for the call's own): its steps in order, each call with its
 * result beside it (by `callId`), a call or a result said again with more in place of the one before it, a result
 * whose call is not kept on its own, and words of one kind that follow one another as one row. Rows are keyed by the
 * subagent too, so what a reader opened in one never opens a row of another.
 */
export function traceRows(trace: SubagentTraceItem[], target: string | null): TraceRow[] {
  const mine = trace.filter((t) => (t.subagentId ?? null) === target);
  const rows: TraceRow[] = [];
  const calls = new Map<string, Extract<TraceRow, { kind: "call" }>>();
  const alone = new Map<string, Extract<TraceRow, { kind: "result" }>>();
  mine.forEach((t, i) => {
    const key = `${target ?? "root"}:${i}`;
    const at = Number(t.at) || 0;
    switch (t.kind) {
      case "tool_call": {
        const label = s(t.label) || s(t.tool) || "tool";
        const was = t.callId ? calls.get(t.callId) : undefined;
        const category = readCategory(t.category);
        const visibility = readVisibility(t.visibility);
        const integration = readIntegration(t.integration);
        if (was) {
          was.label = label;
          was.tool = s(t.tool);
          was.input = t.input;
          if (category) was.category = category;
          if (visibility) was.visibility = visibility;
          if (integration) was.integration = integration;
          break;
        }
        const row: Extract<TraceRow, { kind: "call" }> = { kind: "call", key, callId: t.callId ?? null, label, tool: s(t.tool), input: t.input, result: null, at, ...(category ? { category } : {}), ...(visibility ? { visibility } : {}), ...(integration ? { integration } : {}) };
        if (t.callId) calls.set(t.callId, row);
        rows.push(row);
        break;
      }
      case "tool_result": {
        const call = t.callId ? calls.get(t.callId) : undefined;
        if (call) {
          call.result = t;
          break;
        }
        const was = t.callId ? alone.get(t.callId) : undefined;
        if (was) {
          was.item = t;
          break;
        }
        const row: Extract<TraceRow, { kind: "result" }> = { kind: "result", key, item: t, at };
        if (t.callId) alone.set(t.callId, row);
        rows.push(row);
        break;
      }
      case "done":
        rows.push({ kind: "done", key, status: s(t.status), failed: !!t.isError, text: s(t.text), at });
        break;
      default: {
        const text = s(t.text);
        const last = rows[rows.length - 1];
        // Streamed words the hub could not join (a part's boundary): one row.
        if (last && last.kind === t.kind && (t.kind === "thinking" || t.kind === "reply") && "text" in last) last.text += text;
        else if (text || t.kind === "error") rows.push({ kind: t.kind, key, text, at });
      }
    }
  });
  return rows;
}

/** The subagent of a tree with this id (null: the tree's own top), and the runs above it, the top first. */
export function findRun(run: SubagentRun, id: string | null): { run: SubagentRun; path: SubagentRun[] } | null {
  if (id === null || (run.id ?? null) === id) return { run, path: [] };
  const walk = (at: SubagentRun, above: SubagentRun[], depth: number): { run: SubagentRun; path: SubagentRun[] } | null => {
    if (depth > SUBAGENT_DEPTH + 1) return null;
    for (const c of at.children ?? []) {
      if ((c.id ?? null) === id) return { run: c, path: [...above, at] };
      const found = walk(c, [...above, at], depth + 1);
      if (found) return found;
    }
    return null;
  };
  return walk(run, [], 0);
}

/** The words of a line that say what went wrong, most often. */
const WRONG = /\b(error|errors|failed|failure|fatal|denied|refused|not found|no such|cannot|can't|couldn't|invalid|exception|panicked|timed out|timeout|permission|unauthori[sz]ed|forbidden|traceback)\b/i;
/** The longest reason a tip says. */
const REASON = 160;

const clipped = (line: string, most: number) => (line.length > most ? `${line.slice(0, most - 1).trimEnd()}\u2026` : line);

/**
 * Why an action failed, in a line: the last line of what it returned that says what went wrong, else its last line;
 * a call the turn ended under says so; else its exit code. "" when nothing says.
 */
export function failReason(detail: ActionDetail | null | undefined): string {
  if (!detail) return "";
  const lines = shownOutput(detail.output ?? "")
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l && !/^[\s{}\[\](),]*$/.test(l));
  const line = [...lines].reverse().find((l) => WRONG.test(l)) ?? lines[lines.length - 1] ?? "";
  if (line) return clipped(line, REASON);
  if (detail.closed_by_node) return say("thread.note.fail.endedFirst");
  if (typeof detail.exit_code === "number" && detail.exit_code !== 0) return say("thread.note.fail.exitCode", { code: String(detail.exit_code) });
  return "";
}

/** A record id or a bare ULID (`RAW_ID`), every one in a line: never in a failed turn's line (Details keeps them). */
const TURN_ID = new RegExp(RAW_ID.source, "g");

/** At most this many entries of a list are read for what it says. */
const LIST_SAYS = 8;
/** At most this many times a message that is itself JSON (or holds some) is read for what that says. */
const NEST = 2;

/**
 * What an error in JSON says, by the keys a service says it under, to a few levels (a list: its first entry that says).
 * A message that is itself JSON, or holds some, is read for what that says in turn (`lineOf`), up to `NEST` levels and
 * `JSON_STARTS` brackets; past those it is not parsed, and only JSON cut off before it closed is cut away (`clipIn`).
 * "" when none says.
 */
function saidIn(v: unknown, depth = 0, nest = 0): string {
  if (typeof v === "string") return /[{[]/.test(v) ? lineOf(v, nest + 1) : v.trim();
  if (!v || typeof v !== "object" || depth > 3) return "";
  if (Array.isArray(v)) {
    for (const e of v.slice(0, LIST_SAYS)) {
      const w = saidIn(e, depth + 1, nest);
      if (w) return w;
    }
    return "";
  }
  for (const k of ["message", "error", "detail", "reason"]) {
    const w = saidIn((v as Row)[k], depth + 1, nest);
    if (w) return w;
  }
  return "";
}

/**
 * Where the JSON that starts at `at` (a `{` or `[`) ends: its matching bracket, strings and escapes read past; -1 when
 * it never closes or closes on the other kind.
 */
function jsonEnd(raw: string, at: number): number {
  let depth = 0;
  let quoted = false;
  let escaped = false;
  for (let i = at; i < raw.length; i++) {
    const c = raw[i];
    if (quoted) {
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === '"') quoted = false;
    } else if (c === '"') quoted = true;
    else if (c === "{" || c === "[") depth++;
    else if (c === "}" || c === "]") {
      depth--;
      if (depth === 0) return (raw[at] === "{") === (c === "}") ? i : -1;
      if (depth < 0) return -1;
    }
  }
  return -1;
}

/** At most this many brackets that could start JSON are tried as the start of an error's JSON. */
const JSON_STARTS = 64;
/** A bracket that could start JSON: before a string, a bracket, a number or `true`/`false`/`null` (not `[ERROR]`). */
const JSON_START = /[{[](?=\s*(?:["{[\]}\-\d]|true\b|false\b|null\b))/g;
/** JSON cut off before it closed (or not JSON at all, like Python's dicts): an object's first key, or a list of objects. */
const JSON_CLIPPED = /\{\s*["']|\[\s*\{/;
/** A brace quoted on its own (`'{'`, `"{"`, as parsers name the token they choked on): a word, not JSON. */
const QUOTED_BRACE = /(['"`])\{\1(?![\w"'])/g;
/** Where JSON cut off before it closed starts in `s` (`JSON_CLIPPED`), a brace quoted on its own skipped; null when none. */
const clipIn = (s: string) => JSON_CLIPPED.exec(s.replace(QUOTED_BRACE, (m) => " ".repeat(m.length)));

/** JSON that is more than a word: an object with keys, or a list holding an object or a list (`[503]`, `[]`, `{}` are words). */
const structured = (v: unknown) =>
  Array.isArray(v) ? v.some((e) => e !== null && typeof e === "object") : !!v && typeof v === "object" && Object.keys(v).length > 0;

/** What a failed turn's line never starts or ends with: spaces, colons, commas, semicolons and dashes. */
const LINE_EDGE = /[\s:,;\-]/;
/** What the words before an error's JSON never end with: spaces, colons, commas and dashes (en and em too). */
const LEAD_END = /[\s:,\-\u2013\u2014]/;

/**
 * `s` with each character `edge` matches taken off its end, and its start too unless `start` is false: a character at
 * a time, so in time linear in `s`, where `[…]+$` is tried at each start of a long run that does not end it.
 */
function edgeTrimmed(s: string, edge: RegExp, start = true): string {
  let from = 0;
  let to = s.length;
  if (start) while (from < to && edge.test(s.charAt(from))) from++;
  while (to > from && edge.test(s.charAt(to - 1))) to--;
  return s.slice(from, to);
}

/** `text` up to `to`, each span in `spans` (in order, none inside another) blanked out, its line breaks kept. */
function blanked(text: string, spans: { at: number; end: number }[], to: number): string {
  let out = "";
  let i = 0;
  for (const { at, end } of spans) {
    if (at >= to) break;
    const e = Math.min(end + 1, to);
    out += text.slice(i, at) + text.slice(at, e).replace(/[^\n]/g, " ");
    i = e;
  }
  return out + text.slice(i, to);
}

/**
 * An error in a line, as it came (ids and length are `errorLine`'s): what its JSON says, after the words before it,
 * else its first line of words. Only a bracket that could start JSON is tried as its start (`JSON_START`, at most
 * `JSON_STARTS`), to its matching end, so a tag before it (`[pill-router] 529: {…}`) or a note after it
 * (`{…} [attempt 3/3]`) is never read as the JSON. JSON that is only a word (`contents[4]`, `[503]`, `[1] Killed`, `{}`,
 * `Allowed values ["low","high"]`) is words, except a list that is the whole error (`["upstream timed out"]`), which is
 * read for what it says.
 * - When JSON says: the words before it are the last line above it with words (on its own line or an earlier one),
 *   structured JSON before it that says nothing blanked out, and cut at any JSON cut off before it closed.
 * - When nothing says: the first line of words before the first structured JSON and before any JSON cut off before it
 *   closed (`{"`, `[{`, `{'`, as an engine's clipped stderr leaves it; `clipIn`), so neither stands in the line.
 */
function lineOf(raw: string, nest = 0): string {
  const spans: { at: number; end: number; structured: boolean }[] = [];
  let firstJson = -1;
  if (nest <= NEST) {
    const starts = [...raw.matchAll(JSON_START)].slice(0, JSON_STARTS).map((m) => m.index ?? 0);
    let past = -1;
    for (const at of starts) {
      if (at <= past) continue;
      const end = jsonEnd(raw, at);
      if (end < 0) continue;
      let parsed: unknown;
      try {
        parsed = JSON.parse(raw.slice(at, end + 1));
      } catch {
        // Brackets, not JSON (`[1/3]`): the next one is tried.
        continue;
      }
      past = end;
      const body = structured(parsed);
      // A list of strings is words inside a sentence (`Allowed values ["low","high"]`), but says when it is the whole error.
      const whole = !raw.slice(0, at).trim() && !raw.slice(end + 1).trim();
      const inner = body || (whole && Array.isArray(parsed)) ? saidIn(parsed, 0, nest) : "";
      if (inner) {
        // The words before it on its line: JSON before it on the line that says nothing is blanked out, and JSON cut
        // off before it closed is cut away, so neither stands in the line.
        const words = blanked(raw, spans.filter((s) => s.structured), at).split("\n");
        const masked = blanked(raw, spans, at).split("\n");
        let lead = "";
        for (let k = words.length - 1; k >= 0; k--) {
          const said = words[k] ?? "";
          if (!said.trim()) continue;
          const clip = clipIn(masked[k] ?? "");
          lead = edgeTrimmed((clip ? said.slice(0, clip.index) : said).replace(/\s+/g, " ").trim(), LEAD_END, false);
          break;
        }
        return lead && !inner.includes(lead) ? `${lead}: ${inner}` : inner;
      }
      spans.push({ at, end, structured: body });
      if (body && firstJson < 0) firstJson = at;
    }
  }
  // Nothing said: the first line of words before the first structured JSON, and before any JSON cut off.
  const to = firstJson >= 0 ? firstJson : raw.length;
  const clip = clipIn(blanked(raw, spans, to));
  return (
    raw
      .slice(0, clip ? clip.index : to)
      .split("\n")
      .map((l) => l.trim())
      .find((l) => l && !/^[\s{}\[\](),]*$/.test(l)) ?? ""
  );
}

/**
 * A failed turn's error in a line (`lineOf`): its first line, no ids, no empty brackets, no `{}` after a colon that ends
 * it (`Agent execution error: {}`, an `Error` as `JSON.stringify` gives it; `got {}` and `TypeError: {} is not a
 * function` keep theirs), clipped to `REASON`. "" when no words are left.
 */
function errorLine(raw: string): string {
  // Spaces are made one before the space before a mark is taken, and the ends are trimmed a character at a time: a
  // run of spaces read by a regex that is tried at each of its starts (`\s+[,.]`, `[\s:]+$`) takes time squared.
  const plain = edgeTrimmed(
    (lineOf(raw).split("\n")[0] ?? "")
      .replace(TURN_ID, "")
      .replace(/\(\s*\)|\[\s*\]/g, "")
      .replace(/:\s*\{\s*\}(?:\s*\{\s*\})*\s*$/, "")
      .replace(/\s+/g, " ")
      .replace(/ ([,.:;!?])/g, "$1"),
    LINE_EDGE,
  );
  return /[\p{L}\p{N}]/u.test(plain) ? clipped(plain, REASON) : "";
}

/** An account its person must verify before its provider serves it, as a failed turn's error says. */
export interface TurnVerification {
  harness: "antigravity";
  /** Why, in Google's words. */
  reason: string;
  /** Antigravity let its own sign-in go as it was refused: it must be signed in again. */
  credentialsCleared: boolean;
}

/** The longest address of Google's a person is sent to, as the hub and the harness hold it. */
const VERIFY_URL_MOST = 4096;

/** The one host a person is sent to: no other of Google's, whose pages may be anyone's or send on to any address. */
const VERIFY_HOST = "accounts.google.com";

/**
 * `url`, when it is an address of Google's a person may be sent to (`https`, no name or password in it, no port but 443,
 * its host Google's sign-in itself, visible ASCII with no backslash), else "". The rule the hub and the harness hold it
 * to (`google_verification_url`), held again here on the text itself and on what the browser makes of it.
 */
export function safeGoogleVerificationHref(url: unknown): string {
  if (typeof url !== "string") return "";
  const text = url.trim();
  if (!text || text.length > VERIFY_URL_MOST || !/^[\x21-\x7e]+$/.test(text) || text.includes("\\")) return "";
  if (!/^https:\/\/accounts\.google\.com(?::443)?(?=[/?#]|$)/i.test(text)) return "";
  try {
    const u = new URL(text);
    return u.protocol === "https:" && u.hostname === VERIFY_HOST && !u.username && !u.password && !u.port ? u.href : "";
  } catch {
    return "";
  }
}

/** The one path of it a person is offered to open: where Google goes on with the check it asked for. */
const VERIFY_PATH = "/v3/signin/continue";
/** Where that may send them on once verified: Google's own pages, none anyone may write (`gemini.google.com` serves shared chats) or that send on. */
const VERIFY_FINISH = new Set(["developers.google.com", "cloud.google.com", "codeassist.google.com", "antigravity.google.com", "antigravity.google"]);

/** `text` with its `%xx` read, once; null where one is broken or it says anything but visible ASCII with no backslash. */
function percentDecoded(text: string): string | null {
  try {
    const said = decodeURIComponent(text);
    return /^[\x21-\x7e]*$/.test(said) && !said.includes("\\") ? said : null;
  } catch {
    return null;
  }
}

/** Whether `url` (a `continue=` or `followup=`, decoded) is a page Google may send a verified person on to. */
function finishesAtGoogle(url: string): boolean {
  const host = /^https:\/\/([^/?#]*)/i.exec(url)?.[1];
  return host !== undefined && VERIFY_FINISH.has(host.replace(/:443$/, "").toLowerCase());
}

/**
 * `url`, when it is one a person may be offered to open, else "": an address of `safeGoogleVerificationHref`'s at that one
 * path as it is written, with Google's one-time token in it (`plt=`), that sends on only to a page of Google's own. The
 * rule the hub and the harness offer one by (`google_verification_action_url`), held again here. Whether an error is
 * Google's refusal at all is `safeGoogleVerificationHref`'s to say: one at an address that changed is a refusal still.
 */
export function safeGoogleVerificationActionHref(url: unknown): string {
  const href = safeGoogleVerificationHref(url);
  if (!href) return "";
  const [, path, query = ""] = /^[^:]+:\/\/[^/?#]+([^?#]*)(?:\?([^#]*))?/.exec((url as string).trim()) ?? [];
  if (path !== VERIFY_PATH || new URL(href).pathname !== VERIFY_PATH) return "";
  // `;` parts parameters to some that read them and to others is a value's own (`…=https://ours;@theirs/`): written so,
  // none is known to say what it seems to.
  if (query.includes(";")) return "";
  let token = false;
  for (const said of query.split("&")) {
    const at = said.indexOf("=");
    const name = percentDecoded(at < 0 ? said : said.slice(0, at));
    const value = at < 0 ? "" : said.slice(at + 1);
    if (name === null) return "";
    if (name === "plt") {
      if (!value) return "";
      token = true;
    } else if (/^(continue|followup)$/i.test(name)) {
      const to = percentDecoded(value);
      if (to === null || !finishesAtGoogle(to)) return "";
    }
  }
  return token ? href : "";
}

/** Every link in `text` without its query or fragment: a verification's holds a one-time sign-in. */
const cutLinks = (text: string): string => text.replace(/(https?:\/\/[^\s"'<>`?#]*)[?#][^\s"'<>`]*/gi, "$1");


/**
 * Google asking for Antigravity's account to be verified, from a failed turn's error: the banner's own two lines, as the
 * harness says it, or Google's raw refusal in Antigravity's stderr (`IneligibleUserError`), as a node from before says it
 * behind "isn't signed in". Null for any other error, a mention of either in one's words, and an address not Google's.
 */
function verificationOf(raw: string): TurnVerification | null {
  const lines = raw.split("\n").map((l) => l.trim()).filter(Boolean);
  const link = /^verify your account:\s*(\S+)/i.exec(lines[1] ?? "")?.[1];
  const banner = /^verify your account to continue\.$/i.test(lines[0] ?? "") && !!safeGoogleVerificationHref(link);
  const refusal = /IneligibleUserError([\s\S]*?)Verification URL:\s*["'<(]*([^\s"'<>)]+)/i.exec(raw);
  if (!banner && !safeGoogleVerificationHref(refusal?.[2]?.replace(/[.,;\]]+$/, ""))) return null;
  const said = (banner ? lines.find((l) => /^reason:/i.test(l))?.slice("reason:".length) : undefined) ?? /Reason:([\s\S]*)/i.exec(refusal?.[1] ?? "")?.[1] ?? "";
  const reason = cutLinks(said).replace(/\s+/g, " ").replace(/\.{2,}/g, ".").trim();
  return { harness: "antigravity", reason: clipped(reason || say("thread.verify.reason"), REASON), credentialsCleared: /Cleared credential file/i.test(raw) || (!banner && /isn['’]t signed in/i.test(raw)) };
}

/**
 * A turn that failed, as its end says it: a line that it failed, why in a line when its error says (`reason`), and its
 * error as it came when the line does not say all of it (`detail`, JSON laid out). Never an empty notice: with nothing
 * said, the line alone says whether it failed before it replied. Null for a turn still running or one that did not fail.
 * `verification`: it failed on an account to be verified, said in Google's words, never as signed out.
 */
export function turnFailure(turn: Pick<Extract<Turn, { kind: "ag" }>, "live" | "how" | "error" | "blocks">): { head: string; reason: string; detail: string; verification?: TurnVerification } | null {
  if (turn.live || turn.how !== "failed") return null;
  const raw = (turn.error ?? "").trim();
  const verification = raw ? verificationOf(raw) : null;
  if (verification) return { head: say("thread.verify.head"), reason: verification.reason, detail: cutLinks(shownOutput(raw)), verification };
  const reason = raw ? errorLine(raw) : "";
  const shown = raw ? shownOutput(raw) : "";
  const detail = shown && shown.replace(/\s+/g, " ").trim() !== reason ? shown : "";
  const head = reason ? say("thread.note.fail.turn") : turn.blocks.length ? say("thread.note.fail.turnUnfinished") : say("thread.note.fail.turnUnsaid");
  return { head, reason, detail };
}

/** What an action returned, as a person reads it: JSON laid out (a string of JSON read for what it says), else as it is. */
export function shownOutput(text: string): string {
  const t = text.trim();
  if (!t) return "";
  if (/^[[{"]/.test(t)) {
    try {
      let v: unknown = JSON.parse(t);
      // A string of JSON inside a string: read once more.
      if (typeof v === "string" && /^\s*[[{]/.test(v)) {
        try {
          v = JSON.parse(v);
        } catch {
          return v as string;
        }
      }
      return typeof v === "string" ? v : JSON.stringify(v, null, 2);
    } catch {
      return text.trimEnd();
    }
  }
  return text.trimEnd();
}

/** The most lines of output shown before "Show all". */
export const OUTPUT_LINES = 24;

/** Output cut to `most` lines: the end of a command's (where it says how it went), the start of anything else. */
export function outputClip(text: string, tail: boolean, most = OUTPUT_LINES): { text: string; lines: number; cut: boolean } {
  const lines = text.split("\n");
  if (lines.length <= most) return { text, lines: lines.length, cut: false };
  return { text: (tail ? lines.slice(-most) : lines.slice(0, most)).join("\n"), lines: lines.length, cut: true };
}

/** The input keys that name an action's one target, by the engine's kind of call; the rest are fields. */
const LEAD: Record<string, string> = { exec: "command", readFile: "path", writeFile: "path", editFile: "path", applyPatch: "path", search: "pattern", glob: "pattern", webFetch: "url", webSearch: "query" };
/** Keys a subagent's call is asked its task by. */
const TASK = ["prompt", "task", "description", "message"];
/** What the engine says of a call that is no field of it: its kind, and a tool's name the line above already says. */
const HIDDEN = new Set(["kind", "name", "server", "tool"]);

/**
 * What an action was given, as a person reads it: its one target (the command it ran, the file it read; a subagent's
 * task; an Antigravity call's `CommandLine`, `AbsolutePath`, `TargetFile`, `Query`, `SearchPath` or `Url`), then its
 * other fields by name. The engine's kind of call is never a field, nor a harness's own boilerplate (`toolSummary`,
 * `waitMsBeforeAsync`, `ServerName`, …), its own thread's folder as `cwd` (`threadId`), or a `description` that says
 * the title again in any tense.
 */
export function givenOf(
  input: unknown,
  agent = false,
  title?: string,
  threadId?: string | null,
  toolId?: string,
): { lead: string; code: boolean; fields: Array<[string, unknown]>; script?: true } {
  if (input === null || input === undefined) return { lead: "", code: false, fields: [] };
  if (typeof input !== "object" || Array.isArray(input)) return { lead: "", code: false, fields: [["", input]] };
  const call = input as Record<string, unknown>;
  // A tool server's call and a call the engine has no kind for carry what they were given inside.
  const inner = (call.kind === "mcp" || call.kind === "unknown") && call.input && typeof call.input === "object" && !Array.isArray(call.input) ? (call.input as Record<string, unknown>) : null;
  const all: Record<string, unknown> = inner ? { ...inner } : { ...call };
  if (!inner) delete all.input;
  // A Code Mode script's call (its tool id, or the name its call carries): its source is its one target, drawn as code,
  // never a field. What else it was given (a timeout, a language) stays a field.
  // An `exec` is a script's only where it carries one: a shell `exec` (its `command`) reads as a command below. Another
  // server's tool that only shares a script tool's name (`execute` on some MCP server) is that server's tool, as its
  // line (by its tool id) reads it too.
  const named = call.kind === "mcp" && s(call.server) && s(call.server) !== "pill" ? "" : s(call.tool);
  if (!agent && [toolId, s(call.name), named].some((t) => isCodeModeCall(t, { input: all }))) {
    const source = codeModeSource(all);
    if (source) {
      for (const k of ["code", "script", "source"]) if (all[k] === source) delete all[k];
      for (const k of Object.keys(all)) if (isBoilerplate(k, all[k], title, threadId)) delete all[k];
      const fields: Array<[string, unknown]> = [];
      for (const [k, v] of Object.entries(all)) {
        if ((!inner && HIDDEN.has(k)) || v === null || v === undefined || v === "") continue;
        fields.push([k, v]);
      }
      return { lead: source, code: true, fields, script: true };
    }
  }
  for (const k of Object.keys(all)) if (isBoilerplate(k, all[k], agent ? undefined : title, threadId)) delete all[k];
  let key = agent ? TASK.find((k) => typeof all[k] === "string" && (all[k] as string).trim()) : LEAD[s(call.kind)];
  let pascalCode = false;
  if (!agent && !(key && typeof all[key] === "string" && (all[key] as string).trim())) {
    const found = PASCAL_LEAD.find(([k]) => typeof all[k] === "string" && (all[k] as string).trim());
    if (found) [key, pascalCode] = [found[0], found[1]];
  }
  const lead = key && typeof all[key] === "string" ? (all[key] as string) : "";
  if (key && lead) delete all[key];
  // A subagent's other words for its task say it again, as does its line's own title.
  const same = (v: unknown) => typeof v === "string" && (lead.includes(v.trim()) || (!!title && v.trim() === title.trim()));
  if (agent) for (const k of TASK) if (same(all[k])) delete all[k];
  const fields: Array<[string, unknown]> = [];
  for (const [k, v] of Object.entries(all)) {
    if ((!inner && HIDDEN.has(k)) || v === null || v === undefined || v === "") continue;
    fields.push([k, v]);
  }
  return { lead, code: !agent && (s(call.kind) === "exec" || (pascalCode && !!lead)), fields };
}

/** A message this member sent himself: only those take an edit, not a contact's, another member's or a thread's. */
export function ownMessage(from: Row | null | undefined, me: string | null | undefined): boolean {
  return !!me && from?.kind === "member" && typeof from.member === "string" && from.member === me;
}

// ─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
// The unified thread (UNIFIED_SPEC 7.2, slices T1 to T5, T11 and S6's thread half): one vocabulary for every state, mode
// and kind; which mode each kind is in; the one sentence the live end says; the head's one word; the background lines and
// group; the discussion line; the line of a thread nobody has kept yet; and the rows of "Move to". Pure, so the tests
// read them as they are (`test/uux-wave2-a-thread.test.mjs`).

/** Every state word a card, a row or a line says: the lab's `STATE` (`lab/public/exec/exec.js:11-15`). */
export const STATE: Readonly<Record<string, string>> = stateWords({
  running: "threadBoot.note.state.running",
  queued: "threadBoot.note.state.queued",
  starting: "threadBoot.note.state.starting",
  sending: "thread.note.state.sending",
  unsent: "thread.note.state.unsent",
  done: "threadBoot.note.state.done",
  failed: "threadBoot.note.state.failed",
  stuck: "threadBoot.note.state.stuck",
  stopped: "threadBoot.note.state.stopped",
  stopping: "threadBoot.note.state.stopping",
  timed_out: "threadBoot.note.state.timedOut",
  waiting: "threadBoot.note.state.waiting",
  answered: "threadBoot.note.state.answered",
  sent: "threadBoot.note.state.sent",
  ended: "threadBoot.note.state.ended",
  open: "thread.note.state.open",
  withdrawn: "thread.note.state.withdrawn",
  dismissed: "thread.note.state.dismissed",
  idle: "threadBoot.note.state.idle",
  no_model: "thread.note.state.noModel",
  settled: "threadBoot.note.state.settled",
});

/** The two modes, in one word each, and a question for the member that holds the turn. */
export const MODE = {
  get holds() {
    return say("thread.note.holds");
  },
  get you() {
    return say("thread.note.state.open");
  },
  get background() {
    return say("thread.note.inBackground");
  },
};
export type Mode = keyof typeof MODE;

/** The kinds of mind a thread meets: one icon a kind, the same on a card and on a row; its word; what its Stop says. */
export const KIND = {
  subagent: { icon: "i-fork", get word() { return say("threadBoot.note.subAgent"); }, get stop() { return say("thread.note.stopSubAgent"); } },
  helper: { icon: "i-fork", get word() { return say("threadBoot.note.helperThread"); }, get stop() { return say("thread.note.stopThread"); } },
  made: { icon: "i-fork", get word() { return say("threadBoot.note.otherRoleThread"); }, get stop() { return say("thread.note.stopThread"); } },
  discussion: { icon: "i-bubble", get word() { return say("thread.note.hiveDiscussion"); }, stop: "" },
  consult: { icon: "i-users", get word() { return say("thread.note.secondOpinion"); }, stop: "" },
  peer: { icon: "i-users", get word() { return say("thread.note.peerQuestion"); }, stop: "" },
  ask: { icon: "i-ask", get word() { return say("thread.note.askQuestion"); }, stop: "" },
  job: { icon: "i-term", get word() { return say("thread.note.jobInBackground"); }, get stop() { return say("thread.note.stopJob"); } },
  render: { icon: "i-layers", get word() { return say("thread.note.render"); }, get stop() { return say("thread.note.cancel"); } },
};
export type MindKind = keyof typeof KIND;

/** States a fault colour is for: nothing else on a card or a row has a hue. */
export const BAD_STATES: ReadonlySet<string> = new Set(["failed", "stuck", "timed_out"]);

const alive = (state: string) => state === "running" || state === "queued" || state === "starting" || state === "stuck";

/**
 * A harness sub-agent's mode (gap G1, until `SubagentRun.background` is on the wire): it holds the turn while its own
 * action runs and the thread runs; it is in the background once its turn ended with its action still running (the
 * node's own shape: its card's `background`), or once its action is done and the run still says it runs. Null once it
 * ended.
 */
export function subagentMode(item: Pick<WorkItem, "state">, run: Pick<SubagentRun, "state">, running: boolean, background = false): Mode | null {
  if (item.state === "running") return background ? "background" : running ? "holds" : null;
  return run.state === "running" ? "background" : null;
}

/** The label a harness gives the action of a turn that waits on another thread (gap G6, until the row says it). */
export const WAITED_FOR_THREAD = /^Waited for another thread/i;

/** Whether the last part of the running turn waits on another thread by its own action (gap G6). */
export function waitsByAction(turn: Extract<Turn, { kind: "ag" }> | undefined, running: boolean): boolean {
  if (!running || !turn) return false;
  for (const b of turn.blocks) if (b.kind === "work" && b.items.some((i) => i.kind === "action" && i.state === "running" && WAITED_FOR_THREAD.test(i.text))) return true;
  return false;
}

/**
 * A helper thread's mode, or a thread made for another role: it holds the turn when this thread waits on it
 * (`waits_on_helpers`, else its running "Waited for another thread" action); else, while it is alive, it runs in the
 * background. Null once it ended.
 */
export function helperMode(helper: string, state: string, parent: Row | null | undefined, waitingByAction: boolean): Mode | null {
  if (!alive(state)) return null;
  const waits = Array.isArray(parent?.waits_on_helpers) && (parent!.waits_on_helpers as unknown[]).includes(helper);
  return waits || waitingByAction ? "holds" : "background";
}

/** A second opinion's mode: while it runs, it holds the turn when it was waited on, else it is in the background. */
export function consultMode(b: Pick<ConsultBlock, "state" | "blocking">, running: boolean): Mode | null {
  if (b.state !== "running") return null;
  return b.blocking && running ? "holds" : "background";
}

/**
 * A question between threads' mode. Asked by this one: it holds the turn while it waits on a blocking one (the row's
 * `waiting_on` says so, else the entry); one not waited on stays in the background while no reply has come. Asked of
 * this one: always in the background. Null once it is answered or ended.
 */
export function peerMode(b: Pick<PeerAskBlock, "direction" | "state" | "blocking" | "peerThread">, row: Row | null | undefined, running: boolean): Mode | null {
  if (b.state !== "waiting" && b.state !== "sent") return null;
  if (b.direction === "incoming") return "background";
  const on = row?.waiting_on as Row | null | undefined;
  const held = on ? s(on.thread) === b.peerThread : b.blocking && b.state === "waiting";
  return held && running ? "holds" : "background";
}

/**
 * Whether a question for the member holds the turn: it is open and blocking, and it was raised in the turn that runs
 * (or the thread is at rest, waiting on it). An open ask that holds nothing never makes the head read "Waiting on you"
 * (B15). One the Hive holds (`for_hive`) or a paused project's (`held`) is not the member's yet (`asksMember`).
 */
export function askHolds(ask: Row | null | undefined, row: Row | null | undefined, running: boolean): boolean {
  if (!ask || s(ask.state) !== "open" || ask.blocking !== true || ask.for_hive || ask.held) return false;
  if (!running) return true;
  const turn = s(ask.turn);
  return !turn || turn === s(row?.turn);
}

/** An ask's mode: "Waiting on you" while it holds the turn, else "In the background" while it is open; none while the Hive holds it or it is held. */
export function askMode(ask: Row | null | undefined, row: Row | null | undefined, running: boolean): Mode | null {
  if (!ask || s(ask.state) !== "open" || ask.for_hive || ask.held) return null;
  return askHolds(ask, row, running) ? "you" : "background";
}

/** The background group's own line, folded: "2 in the background". */
export const backgroundWords = (n: number): string => say("thread.note.backgroundCount", { n: String(n) });

/** The group's own line while the thread waits on it (at rest, or a turn held by a row of it): its whole count. */
export const waitingOnBackground = (n: number): string => say("thread.note.waitingOnBackground", { n: String(n) });

/** The background group's one line: "Waiting on 2 in the background" while the thread waits on it, else "2 in the background". */
export const trayHeaderWords = (count: number, waiting: boolean): string => (waiting ? waitingOnBackground(count) : backgroundWords(count));

/** How long the background group's count rests before its wait is said: a burst of changes is said once, as it settled. */
export const TRAY_SAY_MS = 1000;

/** What the background group's line says of the wait: whether the thread waits on it, and its count. */
export interface TrayWait {
  waiting: boolean;
  count: number;
}

/**
 * What the app's announcer says as the group's wait goes from `was` to `now`: its line ("Waiting on 2 in the
 * background") when the thread starts to wait on it or its count changes while it waits, else nothing.
 */
export const trayWaitSaid = (was: TrayWait, now: TrayWait): string | null =>
  now.waiting && now.count > 0 && (!was.waiting || was.count !== now.count) ? trayHeaderWords(now.count, true) : null;

/** What the background group's line holds now, as `traySayer` sees it. */
export interface TraySeen extends TrayWait {
  thread: string;
  /** The pane's rows are in (`trayReadyOf`): the first such sight is where it starts from. */
  ready: boolean;
}

/** The timer `traySayer` waits with: the page's own, or a test's. */
export interface SayTimers {
  set(fn: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

const PAGE_TIMERS: SayTimers = { set: (fn, ms) => setTimeout(fn, ms), clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>) };

/**
 * What the background group says of its wait, as it changes live. What a thread holds once its rows are in (the first
 * `ready` sight) is where it starts from: opening or reloading a thread that already waits says nothing, and what comes
 * in before that is part of opening it. A change is said `TRAY_SAY_MS` after the last one, as the count it settled on:
 * a burst is said once, and a count that comes back to where it was says nothing. Another thread starts again; `stop`
 * lets a pending say go.
 */
export function traySayer(say: (words: string) => void, timers: SayTimers = PAGE_TIMERS): { see(now: TraySeen): void; stop(): void } {
  let from: TrayWait | null = null;
  let latest: (TrayWait & { thread: string }) | null = null;
  let pending: { handle: unknown } | null = null;
  const cancel = () => {
    if (pending) timers.clear(pending.handle);
    pending = null;
  };
  const fire = () => {
    pending = null;
    if (!from || !latest) return;
    const was = from;
    from = { waiting: latest.waiting, count: latest.count };
    const words = trayWaitSaid(was, from);
    if (words) say(words);
  };
  return {
    see(now) {
      const was = latest;
      latest = { thread: now.thread, waiting: now.waiting, count: now.count };
      if (was && was.thread !== now.thread) {
        cancel();
        from = null;
      }
      if (!from) {
        if (now.ready) from = { waiting: now.waiting, count: now.count };
        return;
      }
      if (was && now.waiting === was.waiting && now.count === was.count) return;
      cancel();
      pending = { handle: timers.set(fire, TRAY_SAY_MS) };
    },
    stop: cancel,
  };
}

/**
 * Whether what the background group counts has come in: the thread's window live from the hub (never the device's
 * copy, read before the hub answers) and whole (never its newest turns alone, the rest a moment behind), its row, its
 * tool calls and the threads it started.
 */
export const trayReadyOf = (f: { window: { live?: boolean; loading?: boolean; hydrating?: boolean } | null | undefined; row: unknown; jobs: boolean; threads: boolean }): boolean =>
  !!f.window && f.window.live === true && !f.window.loading && !f.window.hydrating && f.row !== undefined && f.jobs && f.threads;

/**
 * What holds the turn, counted by kind from the background group's own rows (`blocking`): the one source for the live
 * end (`LiveEndFacts.holding`), so the group's line, its rows and the live strip never disagree, a thread found only by
 * its row (`waits_on_helpers`, a running "Waited for another thread") included.
 */
export function trayHolding(items: readonly Pick<TrayItem, "kind" | "blocking">[]): { subagents: number; threads: number; consults: number } {
  const h = { subagents: 0, threads: 0, consults: 0 };
  for (const i of items) {
    if (!i.blocking) continue;
    if (i.kind === "subagent") h.subagents++;
    else if (i.kind === "helper" || i.kind === "made") h.threads++;
    else if (i.kind === "consult") h.consults++;
  }
  return h;
}

/** Whether the thread waits on its background group: it holds something, and the live end says it waits on it. */
export const trayWaitsOn = (says: { kind: LiveEndKind } | null, count: number): boolean => count > 0 && (says?.kind === "holding" || says?.kind === "rest");

export interface LiveEndFacts {
  /** Stop was pressed and the turn has not ended yet. */
  stopping: boolean;
  /** A question for the member holds the turn. */
  askHolds: boolean;
  /** The end of a turn that is not running: it failed, it was stopped, or it waits in the queue. */
  ended: "failed" | "stopped" | "queued" | null;
  stuck: boolean;
  /** The thread a blocking question waits on, by name. */
  peer: string | null;
  /** What holds the turn, by kind: the background group's blocking rows (`trayHolding`). */
  holding: { subagents?: number; threads?: number; consults?: number };
  /** A turn runs now. */
  running: boolean;
  /** What the agent is doing, in its own words ("Thinking", the action it runs). */
  doing: string;
  /** What is alive in the background group: what holds the turn and what runs beside it. */
  background: number;
}

export type LiveEndKind = "stopping" | "you" | "ended" | "stuck" | "peer" | "holding" | "doing" | "rest";

/**
 * The live end's one sentence, the first that fits, in the order of 7.2: Stopping; a question for the member that holds
 * the turn; the end of a turn that is not running; Stuck; a question to another thread that holds the turn; a turn held
 * by a row of the background group; what the agent is doing; and, for a thread at rest, what its background group counts
 * alive (B15). The last two waits ("holding", "rest") are said by the group's own line, never by a line in the flow:
 * "Waiting on N in the background", N the whole group, what holds the turn and what runs beside it alike.
 * Null: nothing to say.
 */
export function liveEndSays(f: LiveEndFacts): { kind: LiveEndKind; text: string } | null {
  if (f.stopping) return { kind: "stopping", text: STATE.stopping! };
  if (f.askHolds) return { kind: "you", text: say("thread.note.live.yourAnswer") };
  if (!f.running && f.ended) return { kind: "ended", text: f.ended === "failed" ? say("thread.note.live.failed") : f.ended === "stopped" ? say("thread.note.live.stopped") : STATE.queued! };
  if (f.stuck) return { kind: "stuck", text: STATE.stuck! };
  if (f.peer && f.running) return { kind: "peer", text: say("thread.note.live.peer", { name: f.peer }) };
  const holds = (f.holding.subagents ?? 0) + (f.holding.threads ?? 0) + (f.holding.consults ?? 0);
  if (holds > 0 && f.running) return { kind: "holding", text: waitingOnBackground(f.background) };
  if (f.running) return { kind: "doing", text: f.doing || say("threadBoot.note.thinking") };
  if (f.background > 0) return { kind: "rest", text: waitingOnBackground(f.background) };
  return null;
}

export interface HeadFacts {
  stopping: boolean;
  /** In a sub-agent's thread, the word off its run. */
  runWord?: string | null;
  askHolds: boolean;
  stuck: boolean;
  queued: boolean;
  running: boolean;
  /**
   * A message of the member's no turn has taken yet, at rest (`pending.ts::sentWait`); "model": a new project's setup with
   * nothing to run on yet (`setupWaits.ts`).
   */
  waits?: "sending" | "unsent" | "starting" | "queued" | "rests" | "model" | null;
  /** How its last turn ended (`last_turn.how`). */
  lastHow: string | null;
  settled: boolean;
}

/**
 * A thread's head word, the first that fits (ruling 33, B15, B8): "Stopping"; a sub-agent's run's word; "Waiting on
 * you" only while a question for the member holds the turn; "Stuck"; "Queued"; "Running"; "Sending", "Waiting to send",
 * "Starting", or "Queued", with a message sent that no turn has taken yet; "Waiting for a model"; "Settled" (an archived thread, even one whose
 * last turn failed, until the owner says otherwise); "Failed"; "Queued" with a message resting in its queue; else "Idle".
 * "Stopped" comes before "Settled".
 */
export function headWord(f: HeadFacts): string {
  if (f.stopping) return "Stopping";
  if (f.runWord) return f.runWord;
  if (f.askHolds) return "Waiting on you";
  if (f.stuck) return "Stuck";
  if (f.queued) return "Queued";
  if (f.running) return "Running";
  if (f.waits === "sending" || f.waits === "unsent" || f.waits === "starting") return f.waits === "sending" ? "Sending" : f.waits === "unsent" ? "Waiting to send" : "Starting";
  if (f.waits === "queued") return "Queued";
  if (f.waits === "model") return "Waiting for a model";
  // Ruling 33: "Stopped" comes before "Settled"; B8 makes the one exception, an archived thread whose last turn
  // failed, which reads "Settled" until the owner says otherwise.
  if (f.lastHow === "interrupted") return "Stopped";
  if (f.settled) return "Settled";
  if (f.lastHow === "failed") return "Failed";
  if (f.waits) return "Queued";
  return "Idle";
}

/** The key of each word `headWord` says of its own. */
const HEAD_SAYS = {
  Stopping: "threadBoot.note.state.stopping",
  "Waiting on you": "thread.note.state.open",
  Stuck: "threadBoot.note.state.stuck",
  Queued: "threadBoot.note.state.queued",
  Running: "threadBoot.note.state.running",
  Sending: "thread.note.state.sending",
  "Waiting to send": "thread.note.state.unsent",
  "Waiting for a model": "thread.note.state.noModel",
  Starting: "threadBoot.note.state.starting",
  Stopped: "threadBoot.note.state.stopped",
  Settled: "threadBoot.note.state.settled",
  Failed: "threadBoot.note.state.failed",
  Idle: "threadBoot.note.state.idle",
} as const satisfies Readonly<Record<string, Key>>;

/** A thread's head word as it is drawn: `headWord` says it in English, which the head is compared by; any other as it is. */
export const headSaid = (word: string): string => (Object.hasOwn(HEAD_SAYS, word) ? say(HEAD_SAYS[word as keyof typeof HEAD_SAYS]) : word);

/** Whether two pieces of plain data (what the wire carries: lists, objects, words, numbers) say the same. */
export function sameData(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return Number.isNaN(a) && Number.isNaN(b);
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (!sameData(a[i], b[i])) return false;
    return true;
  }
  const keys = Object.keys(a);
  if (keys.length !== Object.keys(b).length) return false;
  for (const k of keys) if (!Object.hasOwn(b, k) || !sameData((a as Row)[k], (b as Row)[k])) return false;
  return true;
}

/** `now`, each of its members the one `was` held under the same key where `keep` says it still is; `was` itself where all are. */
function keepEach<T extends { key: string }>(was: readonly T[], now: readonly T[], keep: (old: T, now: T) => T): T[] {
  let places: Map<string, number> | null = null;
  // How far the list moved (members read in before these, or let go of), so most are found with no map of them made.
  let by = 0;
  let all = was.length === now.length;
  const out = now.map((t, i) => {
    let at = i + by;
    if (was[at]?.key !== t.key) {
      places ??= new Map(was.map((x, n) => [x.key, n] as const));
      const found = places.get(t.key);
      if (found === undefined) return (all = false), t;
      by = found - i;
      at = found;
    }
    const kept = keep(was[at]!, t);
    if (kept !== was[i]) all = false;
    return kept;
  });
  return all ? (was as T[]) : out;
}

const keepItem = (old: WorkItem, now: WorkItem): WorkItem => (sameData(old, now) ? old : now);

function keepBlock(old: Block, now: Block): Block {
  if (old.kind === "work" && now.kind === "work") {
    const items = keepEach(old.items, now.items, keepItem);
    const kept = { ...now, items };
    return sameData(old, kept) ? old : kept;
  }
  return sameData(old, now) ? old : now;
}

function keepTurn(old: Turn, now: Turn): Turn {
  if (old.kind === "ag" && now.kind === "ag") {
    const kept = { ...now, blocks: keepEach(old.blocks, now.blocks, keepBlock) };
    return sameData(old, kept) ? old : kept;
  }
  return sameData(old, now) ? old : now;
}

/**
 * The turns just read, each one, each of its blocks and each action in a run of work the very object it was before where
 * it says the same (`was` itself where nothing changed). The transcript is read whole each time a piece streams in, every
 * turn made anew: without this, one word at the end redraws, and guesses the height of, every turn above it. Neither list
 * given is changed.
 */
export function keepTurns(was: readonly Turn[] | undefined, now: Turn[]): Turn[] {
  return was?.length ? keepEach(was, now, keepTurn) : now;
}

/** A tool call in the background, as a thread's job row says it. */
export interface BgJob {
  id: string;
  label: string;
  command: string;
  state: string;
  at: number;
  ended: number | null;
  exit: number | null;
  log: string | null;
}

/**
 * A command's label, as a person reads it (`humanizeJobCommand`): what a well-known command does ("Run Rust tests",
 * "Build the web app"), else its first line that says something, environment, `cd … &&` and shell wrappers taken off,
 * cut to 80 characters. The job's sheet keeps the command whole.
 */
export function jobLabel(command: string): string {
  return humanizeJobCommand(command);
}

/** The label of a job whose command says nothing. It is kept on a turn's lines in English, as every job's label is. */
const A_COMMAND = "A command";

/** A job's label (`BgJob.label`) as it is drawn, in the app's language. */
export const jobSaid = (label: string): string => (label === A_COMMAND ? say("thread.job.aCommand") : saidJob(label));

/**
 * The jobs a thread's agent started, from its job rows: what a member ran (a block's Play) is no tool call of the
 * agent's, so it is left out. Oldest first.
 */
export function bgJobs(rows: Row[]): BgJob[] {
  const out: BgJob[] = [];
  for (const r of rows) {
    const id = s(r.id);
    if (!id) continue;
    if (s((r.by as Row | null | undefined)?.kind) === "member") continue;
    const at = n(r.at) || n(r.started);
    out.push({ id, label: jobLabel(s(r.command)) || A_COMMAND, command: s(r.command), state: s(r.state), at, ended: n(r.ended) || null, exit: typeof r.exit_code === "number" ? r.exit_code : null, log: s(r.log) || null });
  }
  return out.sort((a, b) => a.at - b.at);
}

/** Whether a job is still alive. */
export const jobAlive = (state: string): boolean => state === "queued" || state === "running";

/** How a tool call in the background ended, in its word: in English, by which its line is picked (`BG_ENDED`). */
export function bgEndWord(state: string, log: string | null = null): "Finished" | "Failed" | "Stopped" | "Timed out" {
  if (state === "stopped") return /time(d)? ?out|timeout/i.test(log ?? "") ? "Timed out" : "Stopped";
  if (state === "failed") return /time(d)? ?out|timeout/i.test(log ?? "") ? "Timed out" : "Failed";
  return "Finished";
}

/** The line of a tool call that ended, by how: with nothing said of its time, then with it. */
const BG_ENDED = {
  Finished: ["thread.job.finished", "thread.job.finishedIn"],
  Failed: ["thread.job.failed", "thread.job.failedIn"],
  Stopped: ["thread.job.stopped", "thread.job.stoppedIn"],
  "Timed out": ["thread.job.timedOut", "thread.job.timedOutIn"],
} as const;

/** The words of a background line: where it started, or how and after how long it ended (ruling 27's `dur`). */
export function backgroundLine(b: Pick<Extract<Block, { kind: "background" }>, "edge" | "state" | "label" | "took"> & { log?: string | null }): string {
  const name = jobSaid(b.label);
  if (b.edge === "start") return say("thread.job.started", { name });
  const time = took(b.took);
  const [ended, endedIn] = BG_ENDED[bgEndWord(b.state, b.log ?? null)];
  return time ? say(endedIn, { name, time }) : say(ended, { name });
}

/** When a block began: a run of work by its first piece, every other block by its own start. */
const blockAt = (b: Block): number => (b.kind === "work" ? b.from : b.at);

/**
 * Lines put into the turns by time: each in the agent's turn that holds its time (from its start to its end), before
 * the first block that began after it, else at the end of the last turn that began before it. A line before any turn of
 * the agent's has no place, and is left out. The turns given are not changed: a turn that takes a line is a copy.
 */
function placeByTime(turns: Turn[], lines: Block[]): Turn[] {
  if (!lines.length) return turns;
  const out = turns.slice();
  const copied = new Set<number>();
  for (const line of [...lines].sort((a, b) => blockAt(a) - blockAt(b))) {
    const at = blockAt(line);
    let idx = -1;
    for (let i = 0; i < out.length; i++) {
      const t = out[i]!;
      if (t.kind !== "ag") continue;
      if (t.at <= at) idx = i;
      if (t.at > at) break;
    }
    if (idx < 0) continue;
    if (!copied.has(idx)) {
      const t = out[idx] as Ag;
      out[idx] = { ...t, blocks: t.blocks.slice() };
      copied.add(idx);
    }
    const t = out[idx] as Ag;
    let pos = t.blocks.findIndex((b) => !isFlowLine(b) && blockAt(b) > at);
    if (pos < 0) pos = t.blocks.length;
    // Never the last block of a live turn: what the turn does now is read from its end (the live end, the pal, the
    // Desk). Held back until the turn says more or ends; the background group counts the work meanwhile.
    if (t.live && !t.blocks.slice(pos).some((b) => !isFlowLine(b))) continue;
    t.blocks.splice(pos, 0, line);
  }
  return out;
}

/**
 * A thread's tool calls in the background, as two quiet lines each (T4; gap G3 "Until then"): "Started in the
 * background" at the first block at or after the job was asked for, and the ending line, made from the job's end, where
 * it ended.
 */
export function withBackground(turns: Turn[], jobs: BgJob[]): Turn[] {
  const lines: Block[] = [];
  for (const j of jobs) {
    if (!j.at) continue;
    lines.push({ kind: "background", key: `bg-${j.id}`, job: j.id, label: j.label, edge: "start", state: j.state, log: j.log, took: null, at: j.at, end: j.at });
    if (j.ended && !jobAlive(j.state)) lines.push({ kind: "background", key: `bge-${j.id}`, job: j.id, label: j.label, edge: "end", state: j.state, log: j.log, took: j.ended - j.at, at: j.ended, end: j.ended });
  }
  return placeByTime(turns, lines);
}

/**
 * The label of the action that opened a discussion with Hive (gap G32): `discussion_create`'s, as the hub labels it
 * ("Start a discussion with a project's Hive, …", `hub/src/tools.rs` `label_in`), and the engine's past-tense words.
 */
export const DISCUSSION_ACTION = /^(Start a discussion with a project's Hive|Started a discussion|Opened a discussion)/i;

/** The words of a discussion's line in the flow. */
export const discussionLine = (title: string): string => (title ? say("thread.note.discussion", { title }) : say("thread.note.discussionNew"));

/**
 * Whether a turn of the thread opened a discussion (an action `withDiscussions` pairs a line onto): only then is it worth
 * reading the threads it started from the hub (Wave S3c), to find a discussion the device does not hold.
 */
export function hasDiscussionAction(turns: Turn[]): boolean {
  return turns.some((t) => t.kind === "ag" && t.blocks.some((b) => b.kind === "work" && b.items.some((i) => i.kind === "action" && i.state !== "failed" && DISCUSSION_ACTION.test(i.text))));
}

/**
 * The discussions this thread opened with Hive, each as one quiet line after the action that opened it (S6; gap G32):
 * its discussions alone (settled ones too), in the order they were made, matched in that order to its actions that
 * opened a discussion (`DISCUSSION_ACTION`) and did not fail; a helper or a thread for another role never takes a
 * discussion's place. A discussion no action
 * matches has no line: its lineage row alone shows it. Never the last block of a live turn (`placeByTime`).
 */
/**
 * `whole: false`: the device may not hold every discussion the thread opened (a working set: one settled long ago, one
 * in another project). Lines are paired by order, so one missing earlier discussion would put every later line on the
 * wrong action: while fewer discussions are known than actions opened one, no line is laid in at all.
 */
export function withDiscussions(turns: Turn[], started: Array<{ thread: string; title: string; project: string | null; discussion: boolean }>, opts: { whole?: boolean } = {}): Turn[] {
  if (!started.some((t) => t.discussion)) return turns;
  const actions: Array<{ turn: number; block: number; item: WorkItem }> = [];
  turns.forEach((t, ti) => {
    if (t.kind !== "ag") return;
    t.blocks.forEach((b, bi) => {
      if (b.kind !== "work") return;
      // A failed `discussion_create` opened nothing: it takes no discussion's place.
      for (const i of b.items) if (i.kind === "action" && i.state !== "failed" && DISCUSSION_ACTION.test(i.text)) actions.push({ turn: ti, block: bi, item: i });
    });
  });
  if (opts.whole === false && started.filter((kid) => kid.discussion).length < actions.length) return turns;
  const out = turns.slice();
  const add = new Map<number, Array<{ after: number; line: Block }>>();
  started.filter((kid) => kid.discussion).forEach((kid, i) => {
    const at = actions[i];
    if (!at) return;
    const t = turns[at.turn] as Ag;
    // A live turn whose last block opened it: held back until the turn says more or ends.
    if (t.live && !t.blocks.slice(at.block + 1).some((b) => !isFlowLine(b))) return;
    const list = add.get(at.turn) ?? [];
    list.push({ after: at.block, line: { kind: "discussion", key: `ds-${kid.thread}`, thread: kid.thread, title: kid.title, project: kid.project, at: at.item.end, end: at.item.end } });
    add.set(at.turn, list);
  });
  for (const [ti, list] of add) {
    const t = out[ti] as Ag;
    const blocks = t.blocks.slice();
    // From the last, so the places read before stay right.
    for (const { after, line } of [...list].sort((a, b) => b.after - a.after)) blocks.splice(after + 1, 0, line);
    out[ti] = { ...t, blocks };
  }
  return out;
}

/** Something alive the background group holds: a row that opens what its lineage row opens. */
export interface TrayItem {
  key: string;
  kind: "job" | "subagent" | "helper" | "made" | "consult" | "render";
  /** The row's own icon over its kind's (a render's provider). */
  icon?: string;
  /** It holds the turn (its mode is "holds"): the thread waits on it, and its row says "Waiting on it". */
  blocking?: boolean;
  /** A job's title is its raw command (drawn as code), not what a well-known command does (`namedJobTitle`). */
  code?: boolean;
  /** Line 1: a command, a task, a title or a question. */
  name: string;
  /** Line 2: the kind in words, then who. */
  who: string;
  state: string;
  at: number;
  /** What it opens: a job's sheet, a thread, or a block of this thread. */
  job?: string;
  thread?: string;
  project?: string | null;
  block?: string;
}

/** The group's order: what holds the turn first, then tool calls, then the rest in the order the thread started them. */
export function trayOrder(items: TrayItem[]): TrayItem[] {
  return [...items].sort((a, b) => (a.blocking ? 0 : 1) - (b.blocking ? 0 : 1) || (a.kind === "job" ? 0 : 1) - (b.kind === "job" ? 0 : 1) || a.at - b.at || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
}

/**
 * A background thread row's two lines: the thread's title, then its role (S6). An untitled thread is named by its role,
 * or "New thread"; the second line then says its kind, as it does when no role is set or the title already is the role,
 * so the two lines never say the same thing.
 */
export function backgroundThreadLabels(title: string, role: string, made: boolean): { name: string; who: string } {
  const t = title.trim();
  const r = role.trim();
  const kind = made ? say("threadBoot.note.otherRoleThread") : say("threadBoot.note.helperThread");
  if (t) return { name: t, who: r && r.toLowerCase() !== t.toLowerCase() ? r : kind };
  return { name: r || say("threadBoot.note.newThread"), who: kind };
}

/**
 * What a thread runs in the background now, from its turns: its tool calls still alive, and the sub-agents, helper
 * threads and second opinions alive, both those that hold the turn (`blocking`) and those that run beside it. What ended
 * is not in the group.
 */
export function backgroundOf(turns: Turn[], jobs: BgJob[], helpers: (thread: string, fallback: string) => { state: string; title: string; role: string; made: boolean; project: string | null }, row: Row | null | undefined, running: boolean, waitingByAction: boolean): TrayItem[] {
  const out: TrayItem[] = [];
  for (const j of jobs) if (jobAlive(j.state)) out.push({ key: `job:${j.id}`, kind: "job", name: jobSaid(j.label), who: say("thread.note.toolCall"), state: j.state, at: j.at, job: j.id, code: jobTitleIsCode(j.command) });
  const seen = new Set<string>();
  for (const t of turns) {
    if (t.kind !== "ag") continue;
    for (const b of t.blocks) {
      if (b.kind === "agent") {
        const mode = subagentMode(b.item, b.run, running, b.background);
        if (mode) out.push({ key: `run:${b.key}`, kind: "subagent", blocking: mode === "holds", name: b.run.task || say("threadBoot.note.subAgent"), who: say("threadBoot.note.subAgent"), state: "running", at: b.at, block: b.key });
      }
      if (b.kind === "helper" && !seen.has(b.thread)) {
        seen.add(b.thread);
        const h = helpers(b.thread, b.state);
        const mode = helperMode(b.thread, h.state, row, waitingByAction);
        if (mode) out.push({ key: `thr:${b.thread}`, kind: h.made ? "made" : "helper", blocking: mode === "holds", ...backgroundThreadLabels(h.title, h.role, h.made), state: h.state, at: b.at, thread: b.thread, project: h.project });
      }
      if (b.kind === "consult") {
        const mode = consultMode(b, running);
        if (mode) out.push({ key: `cns:${b.consultId}:t${b.turn}`, kind: "consult", blocking: mode === "holds", name: b.question, who: say("thread.note.secondOpinion"), state: "running", at: b.at, block: b.key });
      }
    }
  }
  return trayOrder(out);
}

/** The most rows the folded "Move to" window lists before it offers a find field (ruling 43). */
export const MOVE_FIND_AT = 8;

/** A place a thread can move to: Home (`id` null) or an open project. */
export interface MoveRow {
  id: string | null;
  name: string;
  /** Where the thread is now: in its place, and not picked. */
  here: boolean;
  project: Row | null;
}

/** "Move to"'s rows: Home first, then every open project by name, the thread's own place among them, "Here now". */
export function moveRows(projects: Row[], current: string | null): MoveRow[] {
  const open = projects.filter((p) => s(p.id) && p.state !== "archived");
  open.sort((a, b) => s(a.name).localeCompare(s(b.name), undefined, { sensitivity: "base" }) || (s(a.id) < s(b.id) ? -1 : 1));
  return [{ id: null, name: say("thread.note.move.home"), here: !current, project: null }, ...open.map((p) => ({ id: s(p.id), name: s(p.name) || say("thread.note.move.project"), here: s(p.id) === current, project: p }))];
}

/** The rows a find field leaves: those whose name holds what was typed, case aside; all of them for nothing typed. */
export function findMoveRows(rows: MoveRow[], query: string): MoveRow[] {
  const q = query.trim().toLowerCase();
  return q ? rows.filter((r) => r.name.toLowerCase().includes(q)) : rows;
}

/** What a refused move says, at the window's foot. */
export const moveRefusedLead = (home: boolean): string => (home ? say("thread.note.move.notOut") : say("thread.note.move.not"));

/** What says whether a thread is an agent's or Pill's discussion that a pin or a reply would list (S6; gap G15). */
export interface UnlistedFacts {
  origin: string;
  /** `origin.hidden`: a check-in the hub opened with Hive, which no list ever shows (`listedThread`). */
  hidden: boolean;
  /** `origin.scope.kind` is `item`: a worker the hub dispatched for an item, never a discussion. */
  dispatched: boolean;
  helper: boolean;
  project: string | null;
  /** Its role is the project's Hive, or it has none yet: a discussion, as `listedThread` reads one. */
  hive: boolean;
  /** Its project's Project setup discussion (`project_setup`): the member's from the start, whoever opened it. */
  setup?: boolean;
  pinned: boolean;
  /** A person wrote in it (`joined_at`, or the turn it took last was a member's). */
  joined: boolean;
  opener: string;
  projectName: string;
}

/**
 * Whether a thread is a discussion an agent or Pill opened with Hive, the kind `listedThread` lists once a member pins
 * it or writes in it (`membersDiscussion`): in a project, in Hive's role or none yet, opened by a thread or the hub.
 * Never a hidden check-in, a dispatched worker, a helper, or a thread in another role (a task): none of those is
 * listed by a pin.
 */
export function agentsDiscussion(f: Omit<UnlistedFacts, "pinned" | "joined" | "opener" | "projectName">): boolean {
  if (!f.project || !f.hive || f.hidden || f.dispatched || f.helper || f.setup) return false;
  return f.origin === "thread" || f.origin === "hub";
}

/**
 * The one line of a thread an agent or Pill opened that no person has kept yet (S6; gap G15): how to keep it. Null
 * for any thread a pin would not list (`agentsDiscussion`), and once it is listed: pinned, or a member wrote in it.
 */
export function unlistedLine(f: UnlistedFacts): string | null {
  if (f.setup || !agentsDiscussion(f) || f.pinned || f.joined) return null;
  const who = f.origin === "hub" ? "Pill" : f.opener || "Hive";
  return f.projectName ? say("thread.note.unlistedIn", { who, project: f.projectName }) : say("thread.note.unlisted", { who });
}
