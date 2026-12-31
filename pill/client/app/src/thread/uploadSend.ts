// A message sent while a file in it still uploads: the composer empties at once and the message waits here, drawn
// where it will land (a bubble at the thread's end, or a strip over the composer for a queued one and a new
// discussion's first), until every file it carries is kept by the hub; then it goes, in the order it was sent.
//
// Two parts:
// - `UploadHandle`: one file going up, apart from any field. The composer's field (`RichEditor.tsx`) starts it and
//   holds it while its chip stands; a send hands it over (`owner: "outgoing"`), so emptying the field or leaving the
//   thread never stops it; Edit hands it back, still going.
// - The outgoing store: each message waiting on its files (`OutgoingSend`), with what it needs to go once they are
//   kept (its `dispatch`, made by the composer at Send, reading nothing of the screen after), and what Edit gives back.

import { createSignal } from "solid-js";
import { isSlowRelay, lineTakesBytes, mayCrossRelay, send } from "../sync";
import { directUpload, hubPipelinesUploads, relayFragment } from "../files/stream";
import { plainReason } from "../attach/format";
import type { InlineCarried, PendingNote, PendingRef } from "../attach/format";
import { DIRECT_UPLOAD_MIN, UploadStopped, inTurn, pieceBytes, uploadFile } from "../attach/transfer";
import { isPictureType } from "../deliverables/adapters/routing";
import { holdReload } from "../shell/unsaved";
import type { Unsaved } from "../shell/unsaved";
import { announce } from "../shell/Announcer";
import { attChip, flat, isChip, serialize, spliceDictated } from "./composerModel";
import type { Chip, Value } from "./composerModel";
import type { Citation } from "../dictation/cite";
import type { DictationHandle } from "../dictation/session";
import type { Brief } from "../route";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/composer";

/** The largest picture drawn small in its chip: a larger one shows its icon, never decoded whole for a thumbnail. */
export const THUMB_MOST = 32 * 1024 * 1024;

/** Pictures uploaded on this page, by attachment (and by upload while one loads): their chips show them small. */
export const thumbs = new Map<string, string>();

/**
 * The files chips stand for, still on this device, by their chip's id: the upload's own while it is on its way, then
 * the hub's (`att_…`) once it keeps it. A press on a chip shows the file from these at once, before (or without) the
 * hub; let go with the chip, as its thumbnail is.
 */
export const localFiles = new Map<string, File>();

/**
 * A value read at once as written, and tracked where it is drawn: a signal's new value is read only once its update has
 * run, and the store acts on a change in the same task that made it.
 */
function cell<T>(init: T): { get: () => T; set: (v: T) => void } {
  let now = init;
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  return {
    get: () => (version(), now),
    set: (v: T) => {
      now = v;
      setVersion((n) => n + 1);
    },
  };
}

/** Every upload of this page still holding bytes here, by its loading chip's id. */
const registry = new Map<string, UploadHandle>();
/** The upload a loading chip stands for, while it holds bytes here. */
export const handleOf = (id: string): UploadHandle | undefined => registry.get(id);

let uploads = 0;
/** A loading chip's id: never a hub's. */
export const nextUploadId = (): string => `up_${++uploads}`;

export type UploadState = "decoding" | "uploading" | "done" | "error" | "cancelled";

/** What the hub kept of a file. */
export interface Resolved {
  id: string;
  name: string;
  mime: string;
  size: number;
}

/** What a loading chip becomes once its file is kept (the token input's `resolve`). */
export type ChipPatch = {
  value: string;
  label: string;
  data: Record<string, unknown>;
};

/**
 * One file going up to the hub. `made`: the file, or one still being made (a pasted picture decoding): `null` from it
 * is nothing to upload, and the handle ends `cancelled` with `empty` set.
 */
export class UploadHandle {
  readonly id: string;
  /** Who holds it: the field while its chip stands there, or a message sent with it. */
  owner: "editor" | "outgoing" = "editor";
  /** The field's word that its chip is gone (taken off, the field closed): an upload the field holds stops then. */
  editorStopped: () => boolean = () => false;
  /** Set when the file being made came to nothing (an empty paste): dropped from a message with nothing said. */
  empty = false;
  readonly state: () => UploadState;
  readonly pct: () => number | null;
  readonly resolved: () => Resolved | null;
  readonly error: () => string | null;
  readonly file: () => File | null;
  readonly name: () => string;
  readonly mime: () => string;
  readonly size: () => number | null;
  readonly thumb: () => string;
  private readonly set: {
    state: (s: UploadState) => void;
    pct: (p: number | null) => void;
    resolved: (r: Resolved | null) => void;
    error: (e: string | null) => void;
    file: (f: File | null) => void;
    thumb: (t: string) => void;
  };
  private aborted = false;
  private attempt: Promise<Resolved>;
  private readonly listeners = new Set<() => void>();

  constructor(made: File | Promise<File | null>, opts: { id?: string; name?: string; mime?: string } = {}) {
    this.id = opts.id ?? nextUploadId();
    const known = made instanceof File ? made : null;
    const state = cell<UploadState>(known ? "uploading" : "decoding");
    const pct = cell<number | null>(null);
    const resolved = cell<Resolved | null>(null);
    const error = cell<string | null>(null);
    const file = cell<File | null>(known);
    const thumb = cell("");
    this.state = state.get;
    this.pct = pct.get;
    this.resolved = resolved.get;
    this.error = error.get;
    this.file = file.get;
    this.thumb = thumb.get;
    this.name = () => this.resolved()?.name ?? this.file()?.name ?? opts.name ?? "pasted-image.png";
    this.mime = () => this.resolved()?.mime ?? (this.file()?.type || opts.mime || "application/octet-stream");
    this.size = () => this.file()?.size ?? null;
    this.set = { state: state.set, pct: pct.set, resolved: resolved.set, error: error.set, file: file.set, thumb: thumb.set };
    registry.set(this.id, this);
    if (known) {
      this.hold(known);
      this.attempt = this.run(known);
    } else {
      this.attempt = (made as Promise<File | null>).then(
        (f) => {
          if (this.aborted) throw new UploadStopped(f?.name ?? this.name());
          if (!f || (this.owner === "editor" && this.editorStopped())) {
            this.empty = !f;
            this.finish("cancelled");
            throw new UploadStopped(f?.name ?? this.name());
          }
          this.set.file(f);
          this.hold(f);
          return this.run(f);
        },
        (e: unknown) => {
          this.empty = true;
          this.finish("cancelled");
          throw e instanceof UploadStopped ? e : new UploadStopped(this.name());
        },
      );
    }
    // Never an unhandled rejection: each reader handles what it reads.
    this.attempt.catch(() => {});
  }

  /** Settles with the current attempt: kept, or why not (`UploadStopped` when it was stopped on purpose). */
  done(): Promise<Resolved> {
    return this.attempt;
  }

  /** The current attempt as its chip's change once kept. */
  chipWork(): Promise<ChipPatch> {
    return this.attempt.then((r) => ({ value: r.id, label: r.name, data: { mime: r.mime, size: r.size, ...(this.thumb() ? { thumb: this.thumb() } : {}) } }));
  }

  /** Whether it is still on its way (being made or sent). */
  active(): boolean {
    const s = this.state();
    return s === "decoding" || s === "uploading";
  }

  /** Called on every change of state (kept, failed, stopped, sent again). */
  listen(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  }

  /** Stopped: what it sends stops at its next piece, its bytes and thumbnail are let go. */
  cancel(): void {
    if (this.state() === "done" || this.state() === "cancelled") return void this.release();
    this.aborted = true;
    this.finish("cancelled");
    this.release();
  }

  /** A failed upload sent again from its bytes, under the same chip. */
  retry(): void {
    const f = this.file();
    if (this.state() !== "error" || !f) return;
    this.aborted = false;
    this.set.error(null);
    this.hold(f);
    this.attempt = this.run(f);
    this.attempt.catch(() => {});
    this.tell();
  }

  /** Its bytes and thumbnail let go, under every id they were held by. */
  release(): void {
    registry.delete(this.id);
    const url = this.thumb();
    if (url) {
      URL.revokeObjectURL(url);
      for (const [id, u] of [...thumbs]) if (u === url) thumbs.delete(id);
      this.set.thumb("");
    }
    const f = this.file();
    for (const [id, held] of [...localFiles]) if (held === f || (id === this.id && !f)) localFiles.delete(id);
  }

  /** The ids its bytes are held under on this device. */
  heldIds(): string[] {
    const f = this.file();
    return f ? [...localFiles].flatMap(([id, held]) => (held === f ? [id] : [])) : [];
  }

  private hold(f: File): void {
    localFiles.set(this.resolved()?.id ?? this.id, f);
    if (!this.thumb() && isPictureType(f.type) && f.size <= THUMB_MOST) {
      const url = URL.createObjectURL(f);
      this.set.thumb(url);
      thumbs.set(this.id, url);
    }
  }

  private finish(s: UploadState): void {
    this.set.state(s);
    this.set.pct(null);
    this.tell();
  }

  private tell(): void {
    for (const fn of [...this.listeners]) fn();
  }

  private run(file: File): Promise<Resolved> {
    this.set.state("uploading");
    const mime = file.type || "application/octet-stream";
    // Any size: whole up to 4 MiB (512 KiB through a relay, 128 KiB on a slow line), else a piece at a time (`transfer.ts`), at most three
    // uploads at once, the rest waiting. A large one says how far it is. Whether it crosses a relay is asked again before
    // each piece (`relay: mayCrossRelay`), so a line that moves is followed.
    const relay = mayCrossRelay();
    const pieces = file.size > pieceBytes(relay, false, isSlowRelay());
    const direct = directUpload();
    // Straight to the hub whole (`putWhole`) tells nothing until it is kept: no measure until a piece is answered.
    const whole = !relay && file.size > DIRECT_UPLOAD_MIN && !!(typeof direct.origin === "function" ? direct.origin() : direct.origin);
    this.set.pct(pieces && !whole ? 0 : null);
    const stopped = () => this.aborted || (this.owner === "editor" && this.editorStopped());
    return inTurn(() =>
      uploadFile((name, args) => send(name, args).answer as Promise<{ ok: boolean; output?: unknown; reason?: unknown }>, file, file.name, mime, {
        fail: (reason) => plainReason(reason, t("composer.upload.notOne", { name: file.name })),
        stopped,
        relay: mayCrossRelay,
        binary: lineTakesBytes,
        direct,
        pipelined: hubPipelinesUploads,
        fragment: relayFragment,
        slow: isSlowRelay,
        onProgress: pieces ? (sent) => !this.aborted && this.set.pct(Math.min(99, Math.floor((sent / file.size) * 100))) : undefined,
      }),
    ).then(
      (o) => {
        if (this.aborted) throw new UploadStopped(file.name);
        const r: Resolved = { id: o.id, name: o.name, mime: o.mime || mime, size: file.size };
        // Held under the hub's id from here on, and no longer under the loading chip's.
        const url = this.thumb();
        if (url) thumbs.set(o.id, url);
        localFiles.set(o.id, file);
        localFiles.delete(this.id);
        this.set.resolved(r);
        this.finish("done");
        return r;
      },
      (e: unknown) => {
        if (this.aborted || e instanceof UploadStopped) {
          if (this.state() !== "cancelled") this.finish("cancelled");
          throw e instanceof UploadStopped ? e : new UploadStopped(file.name);
        }
        this.set.error(e instanceof Error && e.message ? e.message : t("composer.upload.notOne", { name: file.name }));
        this.finish("error");
        throw e;
      },
    );
  }
}

/** How far a message's files are, together. */
export type Progress = { pct: number; files: number } | { indeterminate: true; done: number; files: number };

/**
 * The files' progress as one: weighed by bytes when at least one goes in pieces and every size is known (a file kept
 * counts whole), else how many of them are kept.
 */
export function progressOf(handles: readonly UploadHandle[]): Progress {
  const live = handles.filter((h) => !h.empty);
  const files = live.length;
  const done = live.filter((h) => h.state() === "done").length;
  const sized = live.every((h) => h.size() !== null);
  const chunked = live.some((h) => h.state() === "uploading" && h.pct() !== null);
  if (!sized || !chunked) return { indeterminate: true, done, files };
  let total = 0;
  let sent = 0;
  for (const h of live) {
    const size = h.size()!;
    total += size;
    if (h.state() === "done") sent += size;
    else if (h.pct() !== null) sent += (size * h.pct()!) / 100;
  }
  return { pct: total ? Math.min(99, Math.floor((sent / total) * 100)) : 0, files };
}

/**
 * The words of `value` with each loading chip as the file its upload kept, or (a picture that came to nothing) left
 * out; null while any is still on its way or one failed.
 */
export function resolvedValue(value: Value, handles: readonly UploadHandle[]): Value | null {
  const by = new Map(handles.map((h) => [h.id, h]));
  const out: Value = [];
  for (const seg of value) {
    if (!isChip(seg) || seg.status !== "pending") {
      out.push(seg);
      continue;
    }
    const h = by.get(seg.value);
    if (!h) continue;
    if (h.empty) continue;
    const r = h.resolved();
    if (h.state() !== "done" || !r) return null;
    out.push({ ...attChip(r.id, r.name, r.mime), data: { mime: r.mime, size: r.size } });
  }
  return out;
}

/** What Edit gives back to the composer it was sent from. */
export interface EditBack {
  key: string;
  value: Value;
  handles: UploadHandle[];
  cites: Citation[];
  notes: PendingNote[];
  refs: PendingRef[];
  tagPicks: string[];
  dictated: boolean;
  brief: Brief | null;
}

export type Phase = "uploading" | "sending" | "error";

/**
 * Why a message waiting on its dictation was held at its send: a secret is asked for in its thread and its words look
 * like one (`Composer.tsx`). Never sent as it stands: Edit (and Cancel) only, no Retry.
 */
export const HELD_AS_SECRET = "Looks like a secret — edit to review";

/**
 * The thread a new discussion's waiting messages go to: its id taken at the first Send, made by whichever of them goes
 * first (the first, unless it was edited back or cancelled), the rest sent into it once it is made, never a second.
 */
export interface NewThread {
  /** Its id: a fresh one once the thread made for it was taken back (its first message refused). */
  id: string;
  made: () => boolean;
  setMade: (made: boolean) => void;
  /**
   * Whether the hub took a message of it into the thread made: only then are its messages drawn in that thread
   * (`rehomed`). Made, its first message refused, and the thread kept (written in meanwhile, `removeEmptyThread`): they
   * stay in the strip of the draft they were sent from, where the member still is, the failed one with Retry.
   */
  landed: () => boolean;
  setLanded: (landed: boolean) => void;
}

/** A new discussion's thread, not yet made. */
export function newThread(id: string): NewThread {
  const made = cell(false);
  const landed = cell(false);
  return { id, made: made.get, setMade: made.set, landed: landed.get, setLanded: landed.set };
}

/** A message waiting on its files, as the composer took it at Send. */
export interface OutgoingInput {
  /** The thread it goes to, or none for a new discussion's first message. */
  thread: string | null;
  /** The draft it was written in (`newDraftKey` for a new discussion): where Edit gives it back. */
  key: string;
  /** Drawn as the bubble it will be at the thread's end, or in the strip over the composer (queued, or a new thread). */
  placement: "bubble" | "strip";
  how: "send" | "queue";
  /** A new discussion's message: the thread it goes to (`NewThread`). */
  newThread: NewThread | null;
  /** The field as it was at Send: words and chips in place, the loading ones among them. */
  value: Value;
  handles: UploadHandle[];
  /**
   * Sent while its words were still being written down (`dictation/session.ts` `detach`): it waits on them as on a
   * file, and they go where the caret stood at Send (`caret`, `spliceDictated`), the message signed as dictated.
   */
  dictation?: { handle: DictationHandle; caret: number | null } | null;
  /**
   * Says what happened to it where the member may no longer be looking (a toast): its dictation failed (`failed`), or
   * its words came back as spoken. Left out: only the announcer says it.
   */
  tell?: (words: string, failed: boolean) => void;
  cites: Citation[];
  notes: PendingNote[];
  refs: PendingRef[];
  tagPicks: string[];
  dictated: boolean;
  brief: Brief | null;
  /** Whether it carries anything besides its words and files (citations, comments, references, a brief). */
  carriesMore: boolean;
  /**
   * Sends it, its files kept: `text` the field's words with every chip's token in place, `inline` what they carry.
   * Resolves with why it was not taken, or null once it was. `gone`: runs what it is given in the same beat as the
   * message leaves its bubble or strip row, so what draws it next takes its place with no frame between them.
   */
  dispatch: (text: string, inline: InlineCarried, gone: (run: () => void) => void) => Promise<string | null>;
  /**
   * What it waits on besides its files: its thread's handoff on its way (`handingOff.ts`), null for none. Asked as Send is
   * pressed, so one answered before the message could go is still heard, and again as it would go, for one picked since.
   * Why it was refused: the message is not sent, and says so, until Retry, Edit or Cancel. It waits as on a file.
   */
  waitsFor?: () => Promise<string | null> | null;
  /** Keeps its words (`text` as `dispatch` is given it) on the device from when it first waits so until it goes or is let
   *  go (`waitingWords.ts`): the page may be closed before the handoff is answered. `dictated`: whether they are spoken,
   *  as typed or by its dictation written down since. */
  kept?: { put: (text: string, dictated: boolean) => void; drop: () => void };
}

export interface OutgoingSend extends OutgoingInput {
  id: string;
  at: number;
  phase: () => Phase;
  error: () => string | null;
  /** Failed at the hub's send, every file kept: Retry sends again. */
  sendFailed: () => boolean;
}

interface Inner {
  item: OutgoingSend;
  setPhase: (p: Phase) => void;
  setError: (e: string | null) => void;
  setSendFailed: (b: boolean) => void;
  unlisten: Array<() => void>;
  release: (() => void) | null;
  /** Its dictation came back as spoken: said once. */
  warned: boolean;
  /** The handoff it waits on now (`waitsFor`). */
  gate: Promise<string | null> | null;
  /** Its words are kept on the device (`kept`): it waited on a handoff. */
  safe: boolean;
}

let seq = 0;
const list = cell<readonly OutgoingSend[]>([]);
const items = list.get;
const setItems = (f: (all: readonly OutgoingSend[]) => readonly OutgoingSend[]) => list.set(f(list.get()));
const inner = new Map<string, Inner>();
/** What Edit gave back, by the draft it goes back to: one per draft, never one Edit's taken by another's. */
const editBacks = cell<ReadonlyMap<string, EditBack>>(new Map());

/** Where a message goes in turn: its thread, the one its new discussion makes, else its draft. */
const laneOf = (i: OutgoingInput): string => i.thread ?? i.newThread?.id ?? i.key;
/**
 * A new discussion's message whose thread took one of its messages (`landed`): drawn in that thread as a bubble too.
 * Each stays in the strip it was sent from until it goes itself, so one waiting there is never drawn only in a thread
 * the member was not taken to (they typed meanwhile, or went elsewhere). One whose thread is made but took none yet
 * (its first message on its way, or refused there and the thread kept) is in the strip alone.
 */
const rehomed = (i: OutgoingInput): boolean => !i.thread && !!i.newThread?.landed();

/** Every message waiting on its files, oldest first. */
export const outgoing = items;
/**
 * A new discussion's message whose thread is made but took none of its messages yet (refused there, the thread kept),
 * while a message sent from that thread itself waits behind it in their one lane: drawn in that thread as well as in
 * the strip it was sent from, so what holds the thread's own message, and its Retry, are in reach there too.
 */
const heldInThread = (i: OutgoingInput, thread: string): boolean =>
  !i.thread && !!i.newThread && i.newThread.id === thread && i.newThread.made() && !i.newThread.landed() && items().some((j) => j.thread === thread);
/** The thread's messages drawn as bubbles at its end (a new discussion's, once it made this thread, among them). */
export const outgoingBubbles = (thread: string): OutgoingSend[] =>
  items().filter((i) => (i.thread === thread && i.placement === "bubble") || (rehomed(i) && i.newThread!.id === thread) || heldInThread(i, thread));
/** The draft's messages drawn in the strip over its composer, each until it goes (`rehomed` ones too). */
export const outgoingStrip = (key: string): OutgoingSend[] => items().filter((i) => i.key === key && i.placement === "strip");
/**
 * Whether a message sent now into `lane` (a thread, or the thread a new discussion makes: `leadFor`) would go before one
 * still waiting there, failed ones included: it waits behind them, so nothing goes out of the order it was sent in.
 */
export const waitsBehind = (lane: string): boolean => items().some((i) => laneOf(i) === lane);
/** The thread a new discussion's message sent now goes to: the one its first waiting message will make, if any. */
export const leadFor = (key: string): NewThread | null => items().find((i) => i.key === key && !i.thread && i.newThread && !i.newThread.made())?.newThread ?? null;

/** What Edit gave back for this draft, until its composer takes it (`takeEditBack`). */
export const editBackFor = (key: string): EditBack | null => editBacks.get().get(key) ?? null;
export const takeEditBack = (key: string): void => {
  const all = editBacks.get();
  if (!all.has(key)) return;
  const next = new Map(all);
  next.delete(key);
  editBacks.set(next);
};

/** What its hold on a reload is for: on its way, or failed and waiting for Retry, Edit or Cancel. */
const heldAs = (item: OutgoingSend) => (): Unsaved => (item.phase() === "error" ? "unsent" : "sending");

/** A message waiting on its files: drawn at once, sent as soon as they are all kept and nothing sent before it waits. */
export function sendWhenUploaded(input: OutgoingInput): OutgoingSend {
  const phase = cell<Phase>("uploading");
  const error = cell<string | null>(null);
  const sendFailed = cell(false);
  for (const h of input.handles) h.owner = "outgoing";
  const item: OutgoingSend = { ...input, id: `ups_${++seq}`, at: Date.now(), phase: phase.get, error: error.get, sendFailed: sendFailed.get };
  const st: Inner = { item, setPhase: phase.set, setError: error.set, setSendFailed: sendFailed.set, unlisten: [], release: holdReload(heldAs(item)), warned: false, gate: null, safe: false };
  st.unlisten = input.handles.map((h) => h.listen(() => settleUploads(item.id)));
  if (input.dictation) st.unlisten.push(input.dictation.handle.listen(() => settleUploads(item.id)));
  inner.set(item.id, st);
  setItems((all) => [...all, item]);
  waits(st);
  // Files already kept (or none at all: a message sent behind another): ready at once, in turn.
  queueMicrotask(() => settleUploads(item.id));
  return item;
}

/** Whether it waits on a handoff: the one it took before, or one on its way now, taken here. */
function waits(st: Inner): boolean {
  if (st.gate) return true;
  const on = st.item.waitsFor?.() ?? null;
  if (!on) return false;
  st.gate = on;
  st.safe = true;
  keepWords(st);
  const answered = (why: string | null) => {
    const { id } = st.item;
    if (st.gate !== on || inner.get(id) !== st) return;
    st.gate = null;
    if (why === null) return settleUploads(id);
    if (st.item.phase() === "uploading") return fail(id, why, true);
    // Failed already on a file or its dictation: why it was refused is said over that, so Retry is never pressed unaware.
    st.setError(why);
    st.setSendFailed(true);
  };
  on.then(answered, () => answered(t("composer.box.notSent")));
  return true;
}

/** Its words kept on the device as they are now: a file not kept by the hub yet is left out, its bytes being only here. */
function keepWords(st: Inner): void {
  if (!st.safe || !st.item.kept) return;
  const by = new Map(st.item.handles.map((h) => [h.id, h]));
  const now = spokenValue(st.item).flatMap((seg): Value => {
    if (!isChip(seg) || seg.status !== "pending") return [seg];
    const r = by.get(seg.value)?.resolved();
    return r ? [attChip(r.id, r.name, r.mime)] : [];
  });
  // Spoken where its dictation wrote some of them while it waited, as they are sent (`editOutgoing`).
  const d = st.item.dictation?.handle;
  st.item.kept.put(serialize(now).text, st.item.dictated || (d?.state() === "done" && !!d.text()));
}

/** Its hold on a reload, its listeners and its place in the store let go. */
function drop(id: string): void {
  const st = inner.get(id);
  if (!st) return;
  inner.delete(id);
  if (st.safe) st.item.kept?.drop();
  for (const u of st.unlisten) u();
  st.release?.();
  st.release = null;
  setItems((all) => all.filter((i) => i.id !== id));
}

/** Why its dictation holds it back for good, until Retry, Edit or Cancel: failed (Nothing heard), or stopped elsewhere. */
function dictationFailed(item: OutgoingInput): string | null {
  const d = item.dictation?.handle;
  if (!d) return null;
  if (d.state() === "error") return d.error() ?? t("composer.upload.notWritten");
  if (d.state() === "cancelled") return t("composer.upload.dictStopped");
  return null;
}

/** The words as they go: what was typed, with the dictation's words where the caret stood, once written down. */
export function spokenValue(item: OutgoingInput): Value {
  const d = item.dictation;
  const words = d?.handle.state() === "done" ? d.handle.text() : null;
  return d && words ? spliceDictated(item.value, d.caret, words) : item.value;
}

/** Whether it is still being written down. */
export const transcribing = (item: OutgoingInput): boolean => !!item.dictation?.handle.active();

/** A handle's change: a failed file or dictation puts its message in error; every one done lets it go, in turn. */
function settleUploads(id: string): void {
  const st = inner.get(id);
  if (!st) return;
  const { item } = st;
  keepWords(st);
  const spoke = dictationFailed(item);
  if (spoke && item.phase() === "uploading") {
    st.setError(spoke);
    st.setSendFailed(false);
    // Still held against a reload: what was typed with it is only here until Retry, Edit or Cancel (`drop`).
    st.setPhase("error");
    announce(t("composer.box.notSentWhy", { why: spoke }));
    item.tell?.(spoke, true);
    return;
  }
  if (spoke) return void st.setError(spoke);
  const d = item.dictation?.handle;
  if (d?.state() === "done" && d.cleanupWarning() && !st.warned) {
    st.warned = true;
    item.tell?.(t("composer.upload.asSpoken"), false);
  }
  const failed = item.handles.filter((h) => h.state() === "error");
  // Already failed on its files: another failing says how many now, and nothing more.
  if (item.phase() === "error" && !item.sendFailed() && failed.length) return void st.setError(failed.length > 1 ? t("composer.upload.failedMany", { n: String(failed.length) }) : (failed[0]!.error() ?? t("composer.upload.failed")));
  if (item.phase() !== "uploading") return;
  if (failed.length) {
    st.setError(failed.length > 1 ? t("composer.upload.failedMany", { n: String(failed.length) }) : (failed[0]!.error() ?? t("composer.upload.failed")));
    st.setSendFailed(false);
    // Still held against a reload: what it carries is only here until Retry, Edit or Cancel (`drop`).
    st.setPhase("error");
    announce(t("composer.upload.failed"));
    return;
  }
  pump(laneOf(item));
}

/**
 * Sends the lane's oldest message once it is ready: only ever the oldest. One still on its way, sending, or failed holds
 * every one sent after it, until it goes, or is Retried, Edited or Cancelled.
 */
function pump(lane: string): void {
  const item = items().find((i) => laneOf(i) === lane);
  if (!item || item.phase() !== "uploading") return;
  // Waiting on its own files, or its words still being written down: what was sent after it waits too.
  if (item.handles.some((h) => h.active()) || transcribing(item)) return;
  if (item.dictation && item.dictation.handle.state() !== "done") return;
  // A file stopped elsewhere (not by this message): nothing to send it with.
  if (item.handles.some((h) => h.state() === "cancelled" && !h.empty)) return fail(item.id, t("composer.upload.stopped"), false);
  // Its thread is on its way to what was picked: it goes once that is answered, never on what the thread ran before.
  const st = inner.get(item.id);
  if (st && waits(st)) return;
  void dispatchNow(item.id);
}

function fail(id: string, why: string, atSend: boolean): void {
  const st = inner.get(id);
  if (!st) return;
  st.setError(why);
  st.setSendFailed(atSend);
  // Still held against a reload until Retry, Edit or Cancel (`drop`).
  st.setPhase("error");
  keepWords(st);
  announce(t(atSend ? "composer.box.notSent" : "composer.upload.failed"));
}

async function dispatchNow(id: string): Promise<void> {
  const st = inner.get(id);
  if (!st) return;
  const { item } = st;
  // Its spoken words in place first (the caret counts the loading chips as they stood), then its files as kept.
  const value = resolvedValue(spokenValue(item), item.handles);
  if (!value) return;
  const s = serialize(value);
  // Nothing left to send (a pasted picture that came to nothing, alone): gone, with nothing said.
  if (!s.text.trim() && !s.attachments.length && !s.refs.length && !s.files.length && !item.carriesMore) {
    for (const h of item.handles) h.release();
    drop(id);
    pump(laneOf(item));
    return;
  }
  st.setPhase("sending");
  st.setError(null);
  if (!st.release) st.release = holdReload(heldAs(item));
  let why: string | null;
  const then: Array<() => void> = [];
  try {
    const going = item.dispatch(s.text, { refs: s.refs, attachments: s.attachments, files: s.files }, (run) => void then.push(run));
    // Sent: the device's outbox has it from here on, and would send it again beside words given back.
    if (st.safe) item.kept?.drop();
    why = await going;
  } catch (err) {
    console.error("a message sent while its files uploaded", err);
    why = t("composer.box.notSent");
  }
  // One task with what follows (the bubble gone, or failed): drawn together.
  for (const run of then) run();
  // Gone while it went: nothing more of it.
  if (!inner.has(id)) return pump(laneOf(item));
  if (why !== null) return fail(id, why, true);
  announce(t(item.how === "queue" ? "composer.box.queued" : "composer.box.sent"));
  // Its files are the hub's now: their bytes and thumbnails here are let go with the bubble.
  for (const h of item.handles) h.release();
  drop(id);
  pump(laneOf(item));
}

/** Retry: the files that failed are sent again (those kept stay kept); every file kept, the message is sent again. */
export function retryOutgoing(id: string): void {
  const st = inner.get(id);
  if (!st || st.item.phase() !== "error") return;
  // A dictation that failed and cannot be sent again (nothing heard) holds it for good: Edit or Cancel only.
  const d = st.item.dictation?.handle;
  if (d && (d.state() === "cancelled" || (d.state() === "error" && !d.canRetry()))) return;
  // Every failed file started again first, while the message still reads as failed (a handle's change then settles
  // nothing): only then is it uploading, and settled once, so one still failed is never read as failing anew.
  for (const h of st.item.handles.filter((x) => x.state() === "error")) h.retry();
  if (d?.state() === "error") d.retry();
  st.setError(null);
  st.setSendFailed(false);
  if (!st.release) st.release = holdReload(heldAs(st.item));
  st.setPhase("uploading");
  settleUploads(id);
}

/** Cancel: the files still going stop, their bytes are let go, and the message is gone. */
export function cancelOutgoing(id: string): void {
  const st = inner.get(id);
  // Being sent: the hub may already have it, so it is neither taken back nor said to be.
  if (!st || st.item.phase() === "sending") return;
  // Gone from the store first, its listeners with it: what it waited on, stopped next, settles nothing of it (never a
  // "Not sent. Dictation stopped" said, or a toast, before "Send cancelled").
  drop(id);
  for (const h of st.item.handles) h.cancel();
  st.item.dictation?.handle.cancel();
  announce(t("composer.upload.cancelled"));
  pump(laneOf(st.item));
}

/**
 * Edit: the message stops waiting and goes back to a composer: its words, chips (those still uploading go on, never
 * started again), citations, comments, references, tags and spoken mark. `into`: the thread it was drawn in where Edit
 * was pressed; left out, the draft it was written in. Answers the draft it went back to (none if it could not go).
 */
export function editOutgoing(id: string, into?: string): string | null {
  const st = inner.get(id);
  if (!st || st.item.phase() === "sending") return null;
  const { item } = st;
  // Its words still being written down: nothing to edit yet (Edit is not offered then).
  if (transcribing(item)) return null;
  // Written down: its words come back in place, spoken. Failed: what was typed comes back, the recording let go.
  const d = item.dictation?.handle;
  const spoke = d?.state() === "done" && !!d.text();
  const source = spokenValue(item);
  if (d && !spoke) d.cancel();
  // A file that failed goes up again from its bytes, in the field, where its chip stands.
  for (const h of item.handles) if (h.state() === "error") h.retry();
  // Every file not stopped goes back, kept or still going: the field holds each from then on and lets it go with its
  // chip. Each stays the message's (`owner: "outgoing"`) until the field claims it (`RichEditor`'s `own`).
  const handles = item.handles.filter((h) => !h.empty && h.state() !== "cancelled");
  const kept = new Set(handles.map((h) => h.id));
  // Kept files come back as their kept chips; those still going, as their loading chips; what came to nothing, not at all.
  const value: Value = [];
  for (const seg of source) {
    if (!isChip(seg) || seg.status !== "pending") {
      value.push(seg);
      continue;
    }
    if (!kept.has(seg.value)) continue;
    const h = handles.find((x) => x.id === seg.value)!;
    const r = h.resolved();
    if (h.state() === "done" && r) value.push({ ...attChip(r.id, r.name, r.mime), data: { mime: r.mime, size: r.size } } as Chip);
    else value.push({ ...seg, status: "pending" });
  }
  // Back where Edit was pressed: the composer of the thread it is drawn in (`into`), else the draft it was written in
  // (New's strip). Never by the state of its thread alone: one whose thread is made but not landed may still be taken
  // back (its first message refused and the thread removed), and only the screen it was pressed on is in view. One
  // carrying a brief goes back to New whichever, the only composer that holds one (`carried`); the caller opens New (`editOutgoing` answers where it went).
  const key = into && !item.brief ? into : item.key;
  const back: EditBack = {
    key,
    value: flat(value).trim() || value.some(isChip) ? value : [],
    handles,
    cites: item.cites,
    notes: item.notes,
    refs: item.refs,
    tagPicks: item.tagPicks,
    dictated: item.dictated || spoke,
    brief: item.brief,
  };
  // A second Edit before the composer took the first: both come back, the later after the earlier.
  const prior = editBacks.get().get(key);
  const next = new Map(editBacks.get());
  next.set(key, prior ? { ...back, value: [...prior.value, "\n\n", ...back.value], handles: [...prior.handles, ...back.handles], cites: [...prior.cites, ...back.cites], notes: [...prior.notes, ...back.notes], refs: [...prior.refs, ...back.refs], tagPicks: [...new Set([...prior.tagPicks, ...back.tagPicks])], dictated: prior.dictated || back.dictated, brief: back.brief ?? prior.brief } : back);
  editBacks.set(next);
  drop(id);
  pump(laneOf(item));
  return key;
}

/** For the tests and screenshots only: the store and its handles. */
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillUploadSend?: unknown }).__pillUploadSend = { items, progressOf, localFiles, handleOf, editOutgoing, retryOutgoing, cancelOutgoing };
}
