// Computer use in the thread (UNIFIED_SPEC 7.3; slices C1 to C8): the pure rules the thread and its live preview read.
// The steps and the lease are transcript entries (`cua_action`, `cua_lease`) that the turn reader leaves out, so they are
// read here from the window's pieces and laid into the turns by time; a live frame (`CuaPipFrameEvent`) is drawn by
// `CuaPreview.tsx` under the three rules for distance below. Nothing here names a node: the same code path draws a
// screen on this computer and on another machine, in CU's own words (Hive's A13: the app in the head, "Offline" in the
// pill).

import type { Block, Turn, WorkItem } from "./blocks";
import { threadColumn } from "../appearance/metrics";
import { THREAD_COL } from "./turnScrubberModel";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";

const s = (v: unknown): string => (typeof v === "string" ? v : "");
type Rec = Record<string, unknown>;

/** One step of the agent's on the screen, as its entry last said it. */
export interface CuaStep {
  id: string;
  summary: string;
  app: string;
  /** `running`, `completed`, `failed` or `stopped`. */
  status: string;
  at: number;
  end: number;
  /** A small kept picture of the result (gap G9: the node does not send it yet). */
  thumb: string | null;
  error: string;
  /** `missing_permission`, `disabled` (computer use turned off on the machine), `unavailable`, `stopped` or `other`. */
  errorKind: string;
  seq: number;
  /** The machine whose screen it used, when that is not the thread's own (driven from another place). */
  node?: string;
  machine?: string;
}

/** How the thread's hold on the screen stands, by its newest lease entry. */
export type CuaLease = (
  | { state: "active"; at: number }
  | { state: "queued"; position: number; holder: string; at: number }
  | { state: "released"; at: number }
  | { state: "stopped_by_user"; at: number }
) & {
  /** The machine whose screen it is, when that is not the thread's own (driven from another place). */
  node?: string;
  machine?: string;
  /** Who drives it, where it is not the thread's agent: a person took it over, at `humanSince`. */
  controller?: "human";
  humanSince?: number;
};

/** A note of 7.3, in the flow where the work lines are. */
export interface CuaNote {
  key: string;
  text: string;
  at: number;
}

export const NOTE_STOPPED = "Computer use stopped for this turn";
export const NOTE_NO_DRIVER = "Computer use couldn't start";

/** A note as it is drawn. The two above are what it is kept as. */
const noteSaid = (text: string): string => (text === NOTE_STOPPED ? t("thread.cua.noteStopped") : text === NOTE_NO_DRIVER ? t("thread.cua.noteNoDriver") : text);

/** The two stops, never mixed: this one frees the screen and the turn goes on. In English; `stopCuaWord` is what is drawn. */
export const STOP_CUA = "Stop computer use";
export const stopCuaWord = (): string => t("thread.cua.stop");

interface Piece {
  seq: number;
  at: number;
  entry?: Rec;
}

/**
 * The thread's steps (one per action, as its newest entry says it), its newest lease and the notes, from the window's
 * pieces. Another thread's entries are never this thread's (the node sends only the thread's own; the id is checked).
 */
export function readCua(pieces: readonly Piece[], thread: string): { steps: CuaStep[]; lease: CuaLease | null; notes: CuaNote[]; node: string; machine: string } {
  const byId = new Map<string, CuaStep>();
  let lease: CuaLease | null = null;
  // The machine the newest entry names: another place's screen, driven from here.
  let node = "";
  let machine = "";
  const notes: CuaNote[] = [];
  for (const p of pieces) {
    const e = p.entry;
    if (!e) continue;
    if (s(e.kind) === "cua_action") {
      const a = (e.action ?? {}) as Rec;
      const id = s(a.action_id);
      if (!id || (s(a.thread_id) && s(a.thread_id) !== thread)) continue;
      const was = byId.get(id);
      // Its start is set once and said again unchanged: the first said holds.
      const started = was?.at || Number(a.started_at) || p.at;
      const took = Number(a.duration_ms);
      byId.set(id, {
        id,
        summary: s(a.summary) || was?.summary || "Used the screen",
        app: s(a.app_name) || was?.app || "",
        status: s(a.status) || "running",
        at: started,
        end: Number.isFinite(took) && took > 0 ? started + took : p.at,
        thumb: s(a.thumbnail_ref) || was?.thumb || null,
        error: s(a.error),
        errorKind: s(a.error_kind),
        seq: p.seq,
        ...(s(a.node) ? { node: s(a.node) } : was?.node ? { node: was.node } : {}),
        ...(s(a.machine) ? { machine: s(a.machine) } : was?.machine ? { machine: was.machine } : {}),
      });
      node = s(a.node);
      machine = s(a.machine);
      if (s(a.error_kind) === "unavailable" && s(a.status) === "failed" && !notes.some((n) => n.key === `cua-nd-${id}`)) notes.push({ key: `cua-nd-${id}`, text: NOTE_NO_DRIVER, at: started });
    } else if (s(e.kind) === "cua_lease") {
      const l = (e.lease ?? {}) as Rec;
      if (s(l.thread_id) && s(l.thread_id) !== thread) continue;
      const at = Number(l.at) || p.at;
      const st = s(l.state);
      const where = s(l.node) ? { node: s(l.node), ...(s(l.machine) ? { machine: s(l.machine) } : {}) } : {};
      if (st === "active") lease = { state: "active", at, ...where };
      else if (st === "queued") lease = { state: "queued", position: Number(l.position) || 1, holder: s(l.holder_thread_id), at, ...where };
      else if (st === "stopped_by_user") {
        lease = { state: "stopped_by_user", at, ...where };
        notes.push({ key: `cua-stop-${p.seq}`, text: NOTE_STOPPED, at });
      } else if (st === "released") lease = { state: "released", at, ...where };
      node = s(l.node);
      machine = s(l.machine);
    }
  }
  return { steps: [...byId.values()].sort((a, b) => a.at - b.at || a.seq - b.seq), lease, notes, node, machine };
}

/**
 * A step as a work line: its summary, its state in the thread's words, with the step itself beside it. Its kind is the
 * browser's (as the node narrates `pill_cua` calls), so a run's line counts its steps as such: never "Read N files" for
 * "Opened Finder" or "Looked at the screen".
 */
export type CuaItem = WorkItem & { cua: CuaStep };

const ITEM_STATE: Readonly<Record<string, string>> = { running: "running", completed: "done", failed: "failed", stopped: "stopped" };

export function stepItem(step: CuaStep): CuaItem {
  return { kind: "action", text: step.summary, state: ITEM_STATE[step.status] ?? "done", key: `cua:${step.id}`, at: step.at, end: step.end, category: "browser", cua: step };
}

export const isCuaItem = (i: WorkItem): i is CuaItem => !!(i as Partial<CuaItem>).cua;

/**
 * The steps and the notes laid into the turns by time: steps that follow one another in a turn are one run of work (a
 * work fold, folded once the turn ends), a note a line of its own. A step before any of the agent's turns has no place.
 * The turns given are not changed: a turn that takes a line is a copy.
 */
export function withCua(turns: Turn[], steps: readonly CuaStep[], notes: readonly CuaNote[]): Turn[] {
  if (!steps.length && !notes.length) return turns;
  type Ag = Extract<Turn, { kind: "ag" }>;
  const out = turns.slice();
  const copied = new Set<number>();
  const turnAt = (at: number) => {
    let idx = -1;
    for (let i = 0; i < out.length; i++) {
      const t = out[i]!;
      if (t.kind !== "ag") continue;
      if (t.at <= at) idx = i;
      else break;
    }
    return idx;
  };
  const own = (idx: number) => {
    if (!copied.has(idx)) {
      const t = out[idx] as Ag;
      out[idx] = { ...t, blocks: t.blocks.slice() };
      copied.add(idx);
    }
    return out[idx] as Ag;
  };
  const blockAt = (b: Block) => (b.kind === "work" ? b.from : b.at);
  const place = (idx: number, block: Block) => {
    const t = own(idx);
    let pos = t.blocks.findIndex((b) => blockAt(b) > blockAt(block));
    if (pos < 0) pos = t.blocks.length;
    t.blocks.splice(pos, 0, block);
  };
  // Runs of steps: one per turn while nothing of the turn's own came between them.
  let run: { idx: number; items: CuaItem[] } | null = null;
  const flush = () => {
    if (!run || !run.items.length) return;
    const items = run.items;
    const t = out[run.idx] as Ag;
    const last = items[items.length - 1]!;
    place(run.idx, { kind: "work", key: `cua-run-${items[0]!.cua.id}`, items, from: items[0]!.at, to: Math.max(...items.map((i) => i.end)), open: !!t.live && last.state === "running" });
    run = null;
  };
  for (const step of steps) {
    const idx = turnAt(step.at);
    if (idx < 0) continue;
    const t = out[idx] as Ag;
    const between = run && run.idx === idx && t.blocks.some((b) => b.kind !== "work" && blockAt(b) > run!.items[run!.items.length - 1]!.at && blockAt(b) < step.at);
    if (!run || run.idx !== idx || between) {
      flush();
      run = { idx, items: [] };
    }
    run.items.push(stepItem(step));
  }
  flush();
  for (const n of notes) {
    const idx = turnAt(n.at);
    if (idx >= 0) place(idx, { kind: "note", key: n.key, text: noteSaid(n.text), at: n.at, end: n.at });
  }
  return out;
}

// ── The wait line and the screen line (C3) ─────────────────────────────────────────────────────────────────────────

/** "<thread> is using it, #2 in queue". */
export function waitLine(holder: string, position: number): string {
  const n = String(Math.max(1, position));
  return holder ? t("thread.cua.waiting", { name: holder, n }) : t("thread.cua.waitingOther", { n });
}

/** The line shown while the preview is hidden (CU 3.3): the machine is named where it is not this computer. */
export function screenLine(machine: string, here: boolean): string {
  return here || !machine ? t("thread.cua.using") : t("thread.cua.usingOn", { machine });
}

/** The picture's name for a screen reader (CU 4.6). */
export function screenName(machine: string, here: boolean): string {
  return here || !machine ? t("thread.cua.screen") : t("thread.cua.screenOf", { machine });
}

/** The preview's head: the app alone, and the machine only where no app is known (CU 4.3). */
export function headOf(app: string, machine: string, elsewhere = false): string {
  // Driven from another place: the head names the machine too, whatever the thread's own header says.
  if (elsewhere && app && machine) return `${app} · ${machine}`;
  return app || machine || t("thread.cua.computerUse");
}

/** Under a stop that waits for a machine that is away (CU 3.3; A13 kept it). */
export function stopWaitLine(machine: string): string {
  return machine ? t("thread.cua.stopWaits", { machine }) : t("thread.cua.stopWaitsNoName");
}

// ── The live frame (C5): the client's three rules for distance ──────────────────────────────────────────────────────

/** A frame as the preview keeps it: never queued, never aged from the machine's clock. */
export interface Frame {
  seq: number;
  src: string;
  width: number;
  height: number;
  app: string;
  label: string;
  /** What it is a picture of; `""` from a machine that does not say. */
  target: "window" | "desktop" | "";
}

/**
 * The frame to draw: the newest only, and a frame whose `seq` is not higher than the last one drawn is dropped. The
 * frame's own `timestamp_ms` is never read.
 */
export function nextFrame(last: Frame | null, f: { thread_id: string; seq: number; mime_type: string; data_base64: string; width: number; height: number; active_app?: string; last_action_label?: string; target_kind?: string }, thread: string): Frame | null {
  if (f.thread_id !== thread) return null;
  if (last && !(f.seq > last.seq)) return null;
  const mime = /^image\/(png|jpeg|webp)$/.test(f.mime_type) ? f.mime_type : "image/png";
  return { seq: f.seq, src: `data:${mime};base64,${f.data_base64}`, width: f.width, height: f.height, app: f.active_app ?? last?.app ?? "", label: f.last_action_label ?? "", target: f.target_kind === "window" || f.target_kind === "desktop" ? f.target_kind : "" };
}

// ── Forms and the short pane (C5, C6) ───────────────────────────────────────────────────────────────────────────────

export type CuaForm = "tile" | "wide" | "narrow" | "fold";

/** The Tile's width, its gap from the reading column, and its clearance from the pane's end edge, in px. */
export const TILE_W = 216;
export const TILE_GAP = 16;
export const TILE_EDGE = 16;
/** The end gutter a Tile needs (216 + 16 + 16), and the pane that gives it beside the 768px reading column. */
export const TILE_GUTTER = TILE_W + TILE_GAP + TILE_EDGE;
export const TILE_PANE = THREAD_COL + 2 * TILE_GUTTER;
/** The same beside the column of the member's reading width: Full leaves no gutter a Tile could stand in. */
export const tilePane = (pane: number): number => threadColumn(pane) + 2 * TILE_GUTTER;

/**
 * The form, by the pane's width, never the window's: the phone has its own fold, whatever its width. The Tile stands in
 * the end gutter beside the reading column, so it is chosen only where that gutter holds it with 16px to the column and
 * 16px to the edge: the pane gives it (`tilePane`, 1264px beside the default 768px column) and, where it is measured, so does the
 * gutter itself. Both, never either: a gutter measured while the slot row was empty reads half the pane, and a panel
 * beside the thread (the lineage) takes room the gutter does not know of. Else the Wide strip, in
 * flow, so it never lies over the messages or under a panel.
 */
export function formFor(i: { pane: number; coarse: boolean; phone: boolean; gutter?: number }): CuaForm {
  if (i.phone) return "fold";
  if (i.pane < 520) return "narrow";
  if (!i.coarse && i.pane >= tilePane(i.pane) && (i.gutter === undefined || i.gutter >= TILE_GUTTER)) return "tile";
  return "wide";
}

/**
 * The room from a box's end edge to the viewport's (its right edge, its left in a right-to-left page), whole pixels,
 * never negative; `undefined` for a box not laid out (no width).
 */
export function viewportEndRoom(rect: { left: number; right: number; width: number }, viewportWidth: number, rtl: boolean): number | undefined {
  if (!rect.width) return undefined;
  return Math.max(0, Math.floor(rtl ? rect.left : viewportWidth - rect.right));
}

/** The enlarged view's box, in the slot row's own coordinates: from its top to the foot's, across the pane. */
export interface Band {
  left: number;
  width: number;
  height: number;
}

/**
 * The enlarged view's box held inside the pane (the side region left out), from the slot row's place as it is now: it
 * starts at the pane's start edge (`-slotLeft` from the slot row) and is never wider than the pane, so its head's
 * "Stop computer use" and close never run past the pane's end edge, whatever an earlier measure said. A band not
 * measured (no height) is none: the view then takes the slot row's own box.
 */
export function fitBand(band: Band | undefined, live: { slotLeft: number; pane: number } | undefined): Band | undefined {
  if (!band || !(band.height > 0)) return undefined;
  if (!live || !(live.pane > 0)) return band;
  const slotLeft = Math.max(0, Math.min(live.slotLeft, live.pane));
  const width = Math.max(0, Math.min(band.width > 0 ? band.width : live.pane, live.pane));
  return { left: slotLeft ? -slotLeft : 0, width, height: band.height };
}

/**
 * The phone fold's second line: the machine, where the screen is another machine's and the first line does not name it
 * already (no app is known yet, so the head is the machine).
 */
export function foldSecond(head: string, machine: string, here: boolean): string {
  return !here && machine && head !== machine ? machine : "";
}

/** The end gutter a Tile can use: the one measured, held to the room left to the viewport's end edge where that is known. */
export function usableGutter(gutter: number | undefined, toViewportEnd: number | undefined): number | undefined {
  if (gutter === undefined) return toViewportEnd;
  return toViewportEnd === undefined ? gutter : Math.min(gutter, toViewportEnd);
}

/**
 * The Tile's `inset-inline-end`, from the slot row's end edge: 16px past the reading column, so the column keeps its
 * 16px and the edge keeps the rest of the gutter (never under 16px where the Tile was chosen). Never negative overlap.
 */
export function tileEnd(gutter: number): number {
  return -Math.max(0, Math.min(gutter - TILE_EDGE, TILE_W + TILE_GAP));
}

/**
 * A Tile needs 262px between the header and the foot (its 216px-wide box with the step's two lines stacked over the
 * stop, and 8px above it, measured as drawn in #15755), 316px while a stop waits: on any machine.
 */
export const TILE_ROOM = 262;
export const TILE_ROOM_WAITING = 316;
/** A Narrow strip counts 38px taller while a stop waits, 42px on a coarse pointer. */
export const NARROW_WAIT = 38;
export const NARROW_WAIT_COARSE = 42;
/** A fold that would leave the messages under 240px stays closed; while a stop waits it is two small lines and 8px taller. */
export const FOLD_MESSAGES = 240;
/** The fold's own 8px above its line and 8px above its picture (`.cua-fold{padding:8px var(--phx,16px)}`,
 *  `.cua-fold[data-open] .cua-pic-f{margin-top:8px}`): part of its opened height. */
export const FOLD_SLOT_PAD = 16;
export const FOLD_WAIT = 40;
/**
 * A metered session's bar under computer use's preview (`.cua-bar.lsp`), with the room it keeps in the slot row: the
 * kit's tap height (`--u-tap`: 32px, 44px to a finger or on a phone) and its 4px above and below; on the phone 8px under
 * the fold's rule and over the messages (`.phn .th>.th-slot>.cua-bar.lsp`, 68px), elsewhere the slot row's 8px gap
 * above it (`.th>.th-slot{row-gap:8px}`). The messages lose it, so the preview over it counts it.
 */
export function liveBarH(i: { coarse: boolean; phone: boolean }): number {
  return (i.coarse || i.phone ? 44 : 32) + 8 + (i.phone ? 16 : 8);
}
/** A metered session's switch between two or more live (`.lsp-sw`): a tap's height, 8px under the fold's line. */
export function switchH(i: { coarse: boolean; phone: boolean }): number {
  return 8 + (i.coarse || i.phone ? 44 : 32);
}
/** The Wide strip's and the Narrow strip's own heights, as the lab draws them. */
export const WIDE_H = 132;
export const NARROW_H = 168;

/**
 * Whether the form fits the pane, by the room between the header and the foot (`room`); else it draws as its bar.
 * `fold`: the phone's fold, by the height it would take (`foldH`).
 */
export function fits(i: { form: CuaForm; room: number; stopWaits: boolean; coarse: boolean; foldH?: number }): boolean {
  if (i.form === "tile") return i.room >= (i.stopWaits ? TILE_ROOM_WAITING : TILE_ROOM);
  if (i.form === "narrow") return i.room - (NARROW_H + (i.stopWaits ? (i.coarse ? NARROW_WAIT_COARSE : NARROW_WAIT) : 0)) >= FOLD_MESSAGES;
  if (i.form === "fold") return i.room - ((i.foldH ?? 0) + (i.stopWaits ? FOLD_WAIT : 0)) >= FOLD_MESSAGES;
  return i.room - WIDE_H >= FOLD_MESSAGES;
}

// ── "Hide preview": what this device remembers (C8) ─────────────────────────────────────────────────────────────────

/** The threads whose preview is hidden on this device: never on the wire, so another device keeps its own. */
export const HIDDEN_KEY = "pill.cua.hidden";

export function hiddenSet(raw: string | null | undefined): Set<string> {
  try {
    const v = JSON.parse(raw ?? "[]");
    return new Set(Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
  } catch {
    return new Set();
  }
}

export function withHidden(raw: string | null | undefined, thread: string, hide: boolean): string {
  const set = hiddenSet(raw);
  if (hide) set.add(thread);
  else set.delete(thread);
  return JSON.stringify([...set]);
}

// ── Where the hold is read (Review 1, P1-2) ─────────────────────────────────────────────────────────────────────────
// The node says a hold's start once (`Active`); later acquires within it write no entry, and the transcript is read
// through a window of its newest pieces. So the hold is read from the node row's `computer_use.lease` (who holds its
// desktop and who waits), which the node publishes on every lease change, and only where the row says nothing (a node
// from before it did, or none known) from the newest lease entry in the window.

/** The thread's hold as the node row says it; `undefined` when the row says nothing of its lease. */
export function leaseFromNode(computerUse: unknown, thread: string): CuaLease | null | undefined {
  const cu = (computerUse ?? null) as Rec | null;
  const l = (cu?.lease ?? null) as Rec | null;
  if (!cu || !l) return undefined;
  const holder = s(l.holder);
  if (holder && holder === thread) return { state: "active", at: Number(l.since) || 0, ...(l.controller === "human" ? { controller: "human" as const, humanSince: Number(l.human_since) || 0 } : {}) };
  const queued = Array.isArray(l.queued) ? (l.queued as unknown[]).map(s) : [];
  const at = queued.indexOf(thread);
  if (at >= 0) return { state: "queued", position: at + 1, holder, at: 0 };
  return null;
}

/**
 * The hold to draw: the node row's, where it says one; else the newest lease entry in the window. A stop for this turn
 * the transcript says is kept over a row that has let go, so its note and its words stay right. So is a wait the
 * transcript says (Review 2, P2-A): the node writes `Queued` at once but publishes its row only after an acquire
 * returns or on a release or stop, so a fresh wait is missing from the row until the holder next calls. A wait is never
 * left stale there: a dropped one says `Released`, a stop `StoppedByUser`.
 */
export function holdOf(fromNode: CuaLease | null | undefined, fromTranscript: CuaLease | null): CuaLease | null {
  if (fromNode === undefined) return fromTranscript;
  if (fromNode === null && (fromTranscript?.state === "stopped_by_user" || fromTranscript?.state === "queued")) return fromTranscript;
  return fromNode;
}

/**
 * Whether the driven screen is this computer (CU 8; Hive's ruling on P2-6): never on a phone and never in a browser,
 * which runs no node; only in the desktop app on the hub's own machine, when the thread's node is that machine's.
 */
export function isThisComputer(i: { phone: boolean; desktop: boolean; node: string; localNode: string }): boolean {
  return !i.phone && i.desktop && !!i.node && i.node === i.localNode;
}

// ── Taken over by a person ──────────────────────────────────────────────────────────────────────────────────────────

/** Whether the machine takes a takeover of its desktop: one from before it says nothing. */
export const takeoverSupportedFromNode = (computerUse: unknown): boolean => ((computerUse ?? null) as Rec | null)?.takeover_supported === true;

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/**
 * Where a picture of `frame`'s shape is drawn in `box`, fitted whole (`object-fit: contain`): the bars round it left out.
 * `null` where there is nothing to point at: a picture or a box of no size.
 */
export function containRect(box: Box, frame: { width: number; height: number }): Box | null {
  if (![box.width, box.height, frame.width, frame.height].every((n) => Number.isFinite(n) && n > 0)) return null;
  const scale = Math.min(box.width / frame.width, box.height / frame.height);
  const width = frame.width * scale;
  const height = frame.height * scale;
  return { left: box.left + (box.width - width) / 2, top: box.top + (box.height - height) / 2, width, height };
}

/**
 * A point of the page on a picture drawn at `rect`, from 0 to 1 across and down: `null` off it (its bars), or held to its
 * edge where `held` (the end of a drag that began on it).
 */
export function normPoint(at: { x: number; y: number }, rect: Box | null, held = false): { x: number; y: number } | null {
  if (!rect) return null;
  const x = (at.x - rect.left) / rect.width;
  const y = (at.y - rect.top) / rect.height;
  if (!Number.isFinite(x) || !Number.isFinite(y)) return null;
  if (!held && (x < 0 || x > 1 || y < 0 || y > 1)) return null;
  const hold = (v: number) => Math.min(1, Math.max(0, v));
  return { x: hold(x), y: hold(y) };
}
