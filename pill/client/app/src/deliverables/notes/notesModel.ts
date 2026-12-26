// The Notes overlay's and Pending Tray's logic, kept apart from the views so it is tested in Node: which notes show
// where, their marker numbers, the tray's one-line summary, the commands the tray sends (draft edit, author-only
// discard, batch send) and the proposal banner.

import {
  DELIVERABLE_COMMANDS,
  describeSelector,
  describeSelectorParts,
  noteAnchorBadge,
  noteBodyError,
  noteSelectorFor,
  pinFreshness,
  sameActor,
  selectorKey,
  type Actor,
  type DeliverableId,
  type DeliverableRevisionId,
  type HeldEditsRecord,
  type DeliverableNoteId,
  type DeliverableNoteRecord,
  type DeliverableNoteReply,
  type DeliverablePinRecord,
  type DeliverableRevisionRecord,
  type DeliverableSelector,
  type NoteBatchReplyArgs,
  type NoteDiscardArgs,
  type NoteRefArg,
  type NoteResolvedRef,
  type NoteSendBatchArgs,
  type NoteStoredFile,
  type NoteUpdateArgs,
  type ProposalDecision,
  type ResolveProposalArgs,
  type ThreadId,
} from "../types";
import type { DeliverableSurfaceNote } from "../adapterContract";
import { openKind } from "../../asks/noteWords";

export type NotesFilter = "open" | "resolved";

export interface NotesPartition {
  /** The viewer's own unsent drafts, oldest first: the Pending Tray. */
  drafts: DeliverableNoteRecord[];
  open: DeliverableNoteRecord[];
  resolved: DeliverableNoteRecord[];
}

const byCreated = (a: DeliverableNoteRecord, b: DeliverableNoteRecord) => a.created_at - b.created_at || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
/**
 * Sent notes in the order they were sent (`sent_at`, else when written), so sending an old draft adds a number after
 * the others rather than renumbering newer notes for everyone (`#10613` P2-1).
 */
const bySent = (a: DeliverableNoteRecord, b: DeliverableNoteRecord) => (a.sent_at ?? a.created_at) - (b.sent_at ?? b.created_at) || byCreated(a, b);

/**
 * Sorts notes into the tray (drafts the viewer wrote) and the overlay (sent notes, open or resolved). Someone else's
 * draft is never shown, even if a read returned it.
 */
export function partitionNotes(notes: readonly DeliverableNoteRecord[], me: Actor | null | undefined): NotesPartition {
  const drafts: DeliverableNoteRecord[] = [];
  const open: DeliverableNoteRecord[] = [];
  const resolved: DeliverableNoteRecord[] = [];
  for (const n of notes) {
    if (n.batch_state === "draft") {
      if (sameActor(n.author, me)) drafts.push(n);
      continue;
    }
    (n.status === "resolved" ? resolved : open).push(n);
  }
  drafts.sort(byCreated);
  open.sort(bySent);
  resolved.sort(bySent);
  return { drafts, open, resolved };
}

/**
 * The notes the surface shows (`#10801` P1-5). A discarded draft is gone for good (`note_discard` deletes it). A sent
 * one keeps its id and only turns `sent`: it is hidden only while a read still calls it a draft (the host has not
 * caught up), so once the host reads it again as sent it is back in the Open list, the count and the markers.
 */
export function liveNotes<N extends Pick<DeliverableNoteRecord, "id" | "batch_state">>(notes: readonly N[], discarded: ReadonlySet<string>, sent: ReadonlySet<string>): N[] {
  return notes.filter((n) => !discarded.has(n.id) && !(n.batch_state === "draft" && sent.has(n.id)));
}

/** What the overlay lists for a filter, plus the viewer's drafts (shown as pending markers on the canvas). */
export function visibleNotes(p: NotesPartition, filter: NotesFilter): DeliverableNoteRecord[] {
  return filter === "resolved" ? p.resolved : [...p.open, ...p.drafts];
}

/**
 * Marker numbers: sent notes count 1, 2, 3… in the order they were sent, stable as others resolve; drafts follow after
 * the sent ones. The same place (one anchor) keeps one number for all its notes.
 */
export function markerNumbers(p: NotesPartition): Map<string, number> {
  const out = new Map<string, number>();
  const byPlace = new Map<string, number>();
  let n = 0;
  for (const note of [...[...p.open, ...p.resolved].sort(bySent), ...p.drafts]) {
    const place = selectorKey(note.selector);
    let num = byPlace.get(place);
    if (num === undefined) {
      num = ++n;
      byPlace.set(place, num);
    }
    out.set(note.id, num);
  }
  return out;
}

/**
 * Each card's label in the rail: its marker number, and where several notes share one place (and so one marker,
 * `markerNumbers`), a letter for each in the same order (`1a`, `1b`, …; past `z`, `1.27`), so no two cards read the same
 * `1` (#36396 m11). The canvas's markers keep the bare number: one marker for the place.
 */
export function cardLabels(p: NotesPartition, numbers: Map<string, number> = markerNumbers(p)): Map<string, string> {
  const order = [...[...p.open, ...p.resolved].sort(bySent), ...p.drafts];
  const shared = new Map<number, number>();
  for (const note of order) {
    const num = numbers.get(note.id);
    if (num !== undefined) shared.set(num, (shared.get(num) ?? 0) + 1);
  }
  const seen = new Map<number, number>();
  const out = new Map<string, string>();
  for (const note of order) {
    const num = numbers.get(note.id);
    if (num === undefined) continue;
    if ((shared.get(num) ?? 0) < 2) {
      out.set(note.id, String(num));
      continue;
    }
    const i = (seen.get(num) ?? 0) + 1;
    seen.set(num, i);
    out.set(note.id, i <= 26 ? `${num}${String.fromCharCode(96 + i)}` : `${num}.${i}`);
  }
  return out;
}

/** The notes an adapter is handed, each carrying the rail's number (`DeliverableSurfaceNote`), so no adapter renumbers. */
export function withNumbers(notes: readonly DeliverableNoteRecord[], numbers: Map<string, number>): DeliverableSurfaceNote[] {
  return notes.map((n) => ({ ...n, number: numbers.get(n.id) ?? 0 }));
}

const plural =(n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/**
 * What waits to be sent, in one line (7.1): `2 notes, 1 reply, 1 cell edit`; "" when nothing waits. Replies that wait
 * (8.3) are counted after the notes.
 */
export function traySummary(draftCount: number, pendingEdits = 0, editNoun = "edit", replyCount = 0): string {
  const parts: string[] = [];
  if (draftCount > 0) parts.push(plural(draftCount, "note", "notes"));
  if (replyCount > 0) parts.push(plural(replyCount, "reply", "replies"));
  if (pendingEdits > 0) parts.push(plural(pendingEdits, editNoun, `${editNoun}s`));
  return parts.join(", ");
}

/**
 * The foot's words while something waits, as scannable tokens: `Your edits (rev 4 → 6) · 2 notes, 1 reply`. The tray
 * names itself "Ready to send"; the line says only what is in it.
 */
export function trayLine(summary: string): string {
  return summary;
}

// ------------------------------------------------------------------------------------- edits not yet returned

/**
 * The member's own committed revisions the file's thread has not been sent yet (autosaves and uploaded revisions are
 * held for one "Send updates to thread", `hold_wake`): from the revision they were made on to the head.
 */
export interface UnreturnedEditsSummary {
  /** The revision the edits start from (`edits_from`), and its number. */
  fromRevision: DeliverableRevisionId;
  fromSeq: number;
  /** The head they reach, and its number. */
  toRevision: DeliverableRevisionId;
  toSeq: number;
  /** The member's revisions in `(from, to]`, oldest first. */
  editRevisionIds: DeliverableRevisionId[];
  /** Scannable words: `Your edits (rev 4 → 6)`, `3 cells edited (rev 4 → 5)`, `Revised file (rev 4 → 5)`. */
  headline: string;
}

/** The summary the member's revision upload commits with (`Upload revised file`). */
export const UPLOADED_REVISION_SUMMARY = "Uploaded revised file";

/**
 * The member's held edits still to be returned, as the tray says them (`#19158` P2-7). The hub works out the range
 * (`held_edits`: their own held saves, never a provider pull or a save that woke its thread already, with no limit of
 * revisions read); `revisions` (the newest read) give one save's own words. None when the hub holds none, or when the
 * member dismissed them up to `dismissed` (this device's own marker, `returnedEdits.ts`).
 */
export function heldEditsSummary(
  held: HeldEditsRecord | null | undefined,
  revisions: readonly DeliverableRevisionRecord[],
  dismissed?: { revision: DeliverableRevisionId; seq: number } | null,
): UnreturnedEditsSummary | null {
  if (!held || !held.revisions?.length) return null;
  // A save after the dismissed one at the same number (the hub replaced the held head with a newer autosave in its
  // slot) is a later save: only one numbered higher, or the very revision dismissed, stays dismissed.
  if (dismissed && (dismissed.revision === held.to || dismissed.seq > held.to_seq)) return null;
  const range = `(rev ${held.from_seq} → ${held.to_seq})`;
  const only = held.revisions.length === 1 ? revisions.find((r) => r.id === held.revisions[0]) : undefined;
  const headline = only?.summary === UPLOADED_REVISION_SUMMARY ? `Revised file ${range}` : only?.change_set_summary?.headline ? `${only.change_set_summary.headline} ${range}` : `Your edits ${range}`;
  return { fromRevision: held.from, fromSeq: held.from_seq, toRevision: held.to, toSeq: held.to_seq, editRevisionIds: [...held.revisions], headline };
}

/** The tray's tokens: the edits first, then the notes and replies (`Your edits (rev 4 → 6) · 2 notes, 1 reply`). */
export function updatesSummary(edits: Pick<UnreturnedEditsSummary, "headline"> | null | undefined, notes: string): string {
  return [edits?.headline ?? "", notes].filter(Boolean).join(" · ");
}

/** A clock for a chip: `0:12`, `1:02:09` (whole seconds; a note's row keeps the milliseconds). */
function chipClock(us: number): string {
  const t = Math.max(0, Math.floor(us / 1_000_000));
  const h = Math.floor(t / 3600);
  const m = Math.floor(t / 60) % 60;
  const ss = String(t % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/**
 * The Notes field's target chip (`#19158` 1): `Whole file` with no anchor; a moment `at 0:12`; a range `0:12 – 0:52`;
 * any other anchor as its place reads.
 */
export function anchorWords(sel: DeliverableSelector | null | undefined): string {
  if (!sel || sel.kind === "whole") return "Whole file";
  if (sel.kind === "time") return sel.end_us !== undefined && sel.end_us !== sel.start_us ? `${chipClock(sel.start_us)} – ${chipClock(sel.end_us)}` : `at ${chipClock(sel.start_us)}`;
  return describeSelector(sel);
}

/** The one send's words (`#19158` 2.4): to the file's thread, or a new one when it has none. */
export function sendUpdatesWord(standalone: boolean): "Send updates to thread" | "Start thread" {
  return standalone ? "Start thread" : "Send updates to thread";
}

/**
 * The guidance under the Notes field, by the kind of file: what makes an anchor while Notes is open (`#19158` 1). Short
 * tokens joined by commas, never a sentence and never a mid-dot; under a finger (`coarse`) it says tap, and nothing of a
 * key a finger has not. An Office file says what its own kind anchors on (`document`, `spreadsheet`, `presentation`);
 * `office`, a kind not known yet, names all three.
 */
export function notesHint(kind: string | null | undefined, coarse = false): string {
  switch (kind) {
    case "pdf":
      return coarse ? "Highlight text, tap a page to pin, drag to box" : "Highlight text, click a page to pin, drag to box";
    case "image":
      // A finger has no Space key: two fingers pan and zoom.
      return coarse ? "Tap to pin, drag to box" : "Click to pin, drag to box, Space-drag to pan";
    case "video":
    case "audio":
      // A finger has no I or O key.
      return coarse ? "Anchored at the playhead, drag the timeline for a range" : "Anchored at the playhead, drag the timeline for a range, I / O";
    case "office":
      return "Select cells, text or a slide to anchor";
    case "document":
      return "Select text to anchor";
    case "spreadsheet":
      return "Select cells to anchor";
    case "presentation":
      return coarse ? "Tap a slide or select text to anchor" : "Select a slide or text to anchor";
    case "code":
    case "diff":
      return "Select lines to anchor";
    case "data":
      return "Select cells to anchor";
    case "model3d":
      return coarse ? "Tap the model to anchor" : "Click the model to anchor";
    case "markdown":
    case "html":
      return "Select text to anchor";
    default:
      return "";
  }
}

/**
 * The kind `notesHint` speaks for: an Office file by its own kind (`document`, `spreadsheet`, `presentation`) once its
 * name or type says it, else `office`; any other file by its adapter's kind.
 */
export function notesHintKind(adapterKind: string | null | undefined, officeKind: string | null | undefined): string | null | undefined {
  return adapterKind === "office" ? (officeKind ?? "office") : adapterKind;
}

/** The noun pending edits are counted in for a kind of file. */
export function editNounFor(kind: "spreadsheet" | "document" | "presentation" | "other"): string {
  return kind === "spreadsheet" ? "cell edit" : kind === "presentation" ? "slide edit" : "edit";
}

export type CommandPlan<A> = { ok: true; command: string; args: A } | { ok: false; error: string };

/**
 * "Send updates to thread" as one command (`#19158` 2.4): the viewer's drafts (named, so one written in another tab is
 * never swept in), their edits since `edits.fromRevision` and the words typed with them (`text`), in one
 * `deliverable.note_send_batch`, which the hub tells the thread of in ONE wake. With no drafts the batch carries the
 * edits alone (`notes: []`); with neither, nothing (words alone go through the thread).
 */
export function planSendUpdates(
  deliverable: DeliverableId,
  drafts: readonly DeliverableNoteRecord[],
  me: Actor | null | undefined,
  thread?: ThreadId,
  edits?: Pick<UnreturnedEditsSummary, "fromRevision"> | null,
  text?: string,
  replies?: readonly NoteBatchReplyArgs[],
): CommandPlan<NoteSendBatchArgs> {
  const mine = drafts.filter((d) => d.batch_state === "draft" && d.deliverable === deliverable && sameActor(d.author, me));
  // A reply that carries a file or a reference may have no words (#38963).
  const answers = (replies ?? []).filter((r) => !noteBodyError(r.body, !!(r.files?.length || r.refs?.length)));
  if (mine.length === 0 && !edits && answers.length === 0) return { ok: false, error: "No drafts to send" };
  const args: NoteSendBatchArgs = { deliverable, notes: mine.map((d) => d.id) };
  if (thread) args.thread = thread;
  if (edits) args.edits_from = edits.fromRevision;
  // Queued replies ride in the same batch (reply-only too): one event, one wake, never one per reply.
  if (answers.length) args.replies = answers.map((r) => ({ ...r }));
  // The words typed with Send go in the same batch: ONE message, ONE wake (7.3).
  const words = text?.trim();
  // Of any length: the words always go with the batch, whole.
  if (words) args.text = words;
  return { ok: true, command: DELIVERABLE_COMMANDS.noteSendBatch, args };
}

// ------------------------------------------------------------------------------------------- what a note carries

/** What a note, a reply or a draft's edit carries besides its words, as it is sent: file ids and references. */
export interface NoteCarried {
  files: readonly string[];
  refs: readonly NoteRefArg[];
}

/** Whether it carries a file or a reference. */
export function carriesAny(c: Partial<NoteCarried> | null | undefined): boolean {
  return (c?.files?.length ?? 0) > 0 || (c?.refs?.length ?? 0) > 0;
}

/** Each id once, in order; each reference once (by kind and id), as `{ kind, id }` alone. */
function tidy(c: Partial<NoteCarried> | null | undefined): { files: string[]; refs: NoteRefArg[] } {
  const files: string[] = [];
  for (const f of c?.files ?? []) if (f && !files.includes(f)) files.push(f);
  const refs: NoteRefArg[] = [];
  for (const r of c?.refs ?? []) if (r?.id && !refs.some((x) => x.kind === r.kind && x.id === r.id)) refs.push({ kind: r.kind, id: r.id });
  return { files, refs };
}

/** `files` and `refs` for `note_add` or a reply: each only when it holds something (an older hub never sees them empty). */
export function carriedArgs(c: Partial<NoteCarried> | null | undefined): { files?: string[]; refs?: NoteRefArg[] } {
  const t = tidy(c);
  return { ...(t.files.length ? { files: t.files } : {}), ...(t.refs.length ? { refs: t.refs } : {}) };
}

/**
 * What a draft's edit sends of its attachments: a list only where it changed from what the draft had (`had`), as the
 * whole new list, `[]` when the member took the last one off; left out when unchanged (the draft keeps its own).
 */
export function draftCarried(had: Partial<NoteCarried> | null | undefined, now: Partial<NoteCarried> | null | undefined): { files?: string[]; refs?: NoteRefArg[] } {
  const a = tidy(had);
  const b = tidy(now);
  const sameFiles = a.files.length === b.files.length && a.files.every((f, i) => f === b.files[i]);
  const sameRefs = a.refs.length === b.refs.length && a.refs.every((r, i) => r.kind === b.refs[i]!.kind && r.id === b.refs[i]!.id);
  return { ...(sameFiles ? {} : { files: b.files }), ...(sameRefs ? {} : { refs: b.refs }) };
}

/**
 * What a note or a reply carries now, read off its row: file ids and references, each reference by its kind on the
 * wire (the hub resolves a task as `task` and a discussion as `discussion`; they go back as `item` and `thread`).
 */
export function carriedOf(n: { files?: readonly string[]; refs?: readonly { kind: string; id: string }[] } | null | undefined): NoteCarried {
  return tidy({ files: n?.files ?? [], refs: (n?.refs ?? []).map((r) => ({ kind: openKind(r.kind) as NoteRefArg["kind"], id: r.id })) });
}

/**
 * A draft's body edit. Only the author edits a draft, and only while it is one. `voice`: the words saved are (still)
 * spoken ones; left false, the draft's Dictated mark goes (its words were rewritten by hand). `carried`: the draft's
 * files and references as the member left them (`draftCarried` sends only what changed); left out, they stay as they
 * are. A draft that keeps a file or a reference may have no words.
 */
export function planDraftEdit(note: DeliverableNoteRecord, body: string, me: Actor | null | undefined, voice = false, carried?: Partial<NoteCarried> | null): CommandPlan<NoteUpdateArgs> {
  if (note.batch_state !== "draft") return { ok: false, error: "Sent notes can't be edited here" };
  if (!sameActor(note.author, me)) return { ok: false, error: "Only the author can edit a draft" };
  const had = carriedOf(note);
  const change = carried ? draftCarried(had, carried) : {};
  const keeps = carriesAny({ files: change.files ?? had.files, refs: change.refs ?? had.refs });
  const err = noteBodyError(body, keeps);
  if (err) return { ok: false, error: err };
  const args: NoteUpdateArgs = { note: note.id, body, ...change };
  if (voice) args.voice = true;
  return { ok: true, command: DELIVERABLE_COMMANDS.noteUpdate, args };
}

/** `deliverable.note_discard`: the author's own draft only; a sent note stays. */
export function planDiscard(note: DeliverableNoteRecord, me: Actor | null | undefined): CommandPlan<NoteDiscardArgs> {
  if (note.batch_state !== "draft") return { ok: false, error: "Sent notes can't be discarded" };
  if (!sameActor(note.author, me)) return { ok: false, error: "Only the author can discard a draft" };
  return { ok: true, command: DELIVERABLE_COMMANDS.noteDiscard, args: { note: note.id } };
}

/**
 * `deliverable.note_send_batch` for the viewer's drafts, to the deliverable's thread (or the one named). Names the
 * drafts explicitly so a draft written in another tab after the tray rendered is not swept in unseen.
 */
export function planSendBatch(deliverable: DeliverableId, drafts: readonly DeliverableNoteRecord[], me: Actor | null | undefined, thread?: ThreadId): CommandPlan<NoteSendBatchArgs> {
  const mine = drafts.filter((d) => d.batch_state === "draft" && d.deliverable === deliverable && sameActor(d.author, me));
  if (mine.length === 0) return { ok: false, error: "No drafts to send" };
  const args: NoteSendBatchArgs = { deliverable, notes: mine.map((d) => d.id) };
  if (thread) args.thread = thread;
  return { ok: true, command: DELIVERABLE_COMMANDS.noteSendBatch, args };
}

/**
 * A note's row in the overlay: its number, its place, its badge. `viewing` is the revision on the canvas: the place
 * is the remapped one only on the revision the hub remapped it to, as the canvas draws it (`noteSelectorFor`). On the
 * revision it was written on there is nothing to say of its place, so no freshness word is drawn (8.4); elsewhere the
 * word says how sure its place is (`remap_state`), with where it was (`was`) once it moved, or that it is not in this
 * revision (`lost`).
 */
export function noteRow(note: DeliverableNoteRecord, numbers: Map<string, number>, viewing?: string) {
  const onOwn = !viewing || viewing === note.revision;
  const badge = note.batch_state === "draft" ? ("draft" as const) : note.status === "resolved" ? ("resolved" as const) : onOwn ? ("none" as const) : noteAnchorBadge(note);
  const moved = badge === "relocated" && note.remapped_revision === viewing && !!note.remapped_selector;
  return {
    id: note.id,
    number: numbers.get(note.id) ?? 0,
    place: describeSelector(noteSelectorFor(note, viewing)),
    /** The place in its parts: a picture's name gives way in the row; its region (`Box (…)`) never does. */
    placeParts: describeSelectorParts(noteSelectorFor(note, viewing)),
    badge,
    /** "Was 'P&L'!B10:F10": where a relocated note's place was. */
    was: moved ? `Was ${describeSelector(note.selector)}` : "",
    /** The place is not in the revision in view: its words are struck through and no marker is drawn. */
    lost: badge === "unresolved",
    replies: note.replies?.length ?? note.reply_count ?? 0,
  };
}

/**
 * A region's token as the rail says it: `Area`, `Point`, `Whole image`. Its number is on the picture itself, so its
 * coordinates (`Box (40%, 30% · 16%×42%)`, what the thread is told) are the row's tip, never its words.
 */
export function regionWord(token: string): string {
  return token.startsWith("Box") ? "Area" : token.startsWith("Pin") ? "Point" : token;
}

/** A sent note's thread status token (Google Docs–style cards): who spoke last, or who resolved it. */
export interface NoteThreadStatus {
  /** `agent-replied`: open, and the newest reply is an agent's; `resolved`; `open`: nothing to say beyond the tab. */
  kind: "agent-replied" | "resolved" | "open";
  /** The token's words: `Agent replied`, `Resolved by you`, `Resolved by Agent`, `Resolved`; "" for `open`. */
  words: string;
  /** When it was resolved (its relative-time token), when the hub said. */
  at: number | null;
}

/**
 * A sent note's status token: resolved by whom (`resolved_by`, said as the host names actors: You, Agent), else whether
 * the newest reply on an open note is an agent's (`Agent replied`). Compact tokens only, never a sentence.
 */
export function noteThreadStatus(note: Pick<DeliverableNoteRecord, "status" | "replies" | "resolved_by" | "resolved_at">, name: (a: Actor) => string = (a) => (a.kind === "thread" ? "Agent" : "You")): NoteThreadStatus {
  if (note.status === "resolved") {
    const by = note.resolved_by ? name(note.resolved_by) : "";
    return { kind: "resolved", words: by ? `Resolved by ${by === "You" ? "you" : by}` : "Resolved", at: note.resolved_at ?? null };
  }
  const last = note.replies?.at(-1);
  if (last && last.author.kind === "thread") return { kind: "agent-replied", words: "Agent replied", at: last.at ?? null };
  return { kind: "open", words: "", at: null };
}

/** A queued reply's own line inside its card: `You, not sent`, `You, reopening, not sent`. */
export function queuedReplyWords(reopen: boolean): string {
  return reopen ? "You, reopening, not sent" : "You, not sent";
}

/** The card's foot: Reply and Resolve on an open thread; Reply & reopen and Reopen on a resolved one. */
export function threadActions(status: "open" | "resolved"): { reply: string; toggle: string; reopens: boolean } {
  return status === "resolved" ? { reply: "Reply & reopen", toggle: "Reopen", reopens: true } : { reply: "Reply", toggle: "Resolve", reopens: false };
}

/** The line under a note whose place is not in the revision in view: "Its place is not in rev 4." */
export function lostLine(seq: number | undefined): string {
  return seq ? `Its place is not in rev ${seq}.` : "Its place is not in this revision.";
}

// ------------------------------------------------------------------------------------------------ queued replies

/** A reply the member wrote and that waits for Send (8.3; section 18, gap 6), keyed by the note it answers. */
export type QueuedReplies = ReadonlyMap<DeliverableNoteId, string>;

/** The notes whose waiting reply was spoken (the app's mic): it goes with `voice` and shows the Dictated mark. */
export type SpokenReplies = ReadonlySet<DeliverableNoteId>;

/** The resolved notes whose waiting reply opens them again (`Reply & reopen`). */
export type ReopenReplies = ReadonlySet<DeliverableNoteId>;

// ----------------------------------------------------------------------------------------------- proposal banner

export interface ProposalBannerModel {
  show: boolean;
  /** "Rev 13 is proposed", or how many wait when none is in view. */
  head: string;
  /** The banner's sentence: the proposal's summary and counts. */
  words: string;
  /** The revision Accept / Reject / Keep mine act on, when one is in view. */
  revision: DeliverableRevisionRecord | null;
  stale: boolean;
  /** A committed head moved by the viewer's own edit (never set for a proposal). */
  movedByMe: boolean;
  staleWords: string;
  /** Whether the viewer may accept (a thread never accepts its own proposal; a stale proposal is never accepted). */
  canAccept: boolean;
  /** "Keep mine" when the viewer moved the file, "Keep rev 14" when someone else did; "" when fresh. */
  keepWords: string;
  /** The line Ask again sends the thread (9.3): "Propose rev 13's changes again on rev 14."; "" when fresh. */
  askAgain: string;
}

/**
 * The banner over the canvas (9.2, 9.3): shown while proposals wait (`proposed_count > 0`) or a proposed revision is
 * in view. Stale comes from the pin the hub worked out (`is_stale`, `moved_by`); a proposal whose parent is no longer
 * the head is stale too. A stale proposal is never accepted (the hub refuses it, and nothing is rebased over what
 * changed since): its banner offers Keep mine and Ask again instead.
 */
export function proposalBanner(opts: {
  viewing: DeliverableRevisionRecord | null;
  headRevision?: string;
  /** The head's number, for "Keep rev 14" and Ask again's line. */
  headSeq?: number;
  proposedCount: number;
  pin?: Pick<DeliverablePinRecord, "is_stale" | "moved_by" | "pinned_state" | "revision"> | null;
  me: Actor | null | undefined;
}): ProposalBannerModel {
  const viewing = opts.viewing && opts.viewing.state === "proposed" ? opts.viewing : null;
  const count = Math.max(0, opts.proposedCount);
  if (!viewing && count === 0) return { show: false, head: "", words: "", revision: null, stale: false, movedByMe: false, staleWords: "", canAccept: false, keepWords: "", askAgain: "" };
  let stale = false;
  let movedByMe = false;
  let blocksAccept = false;
  let staleWords = "";
  let mine = false;
  // A pin speaks only for the revision it pins: a stale pin on a committed revision says nothing about a fresh
  // proposal in view, which is judged by its own base below.
  const pinFor = opts.pin && (!viewing || !opts.pin.revision || opts.pin.revision === viewing.id) ? opts.pin : null;
  if (pinFor) {
    const f = pinFreshness(pinFor, opts.me);
    stale = f.stale;
    movedByMe = f.movedByMe;
    blocksAccept = f.blocksAccept;
    staleWords = f.words;
    mine = f.stale && sameActor(pinFor.moved_by, opts.me);
  }
  // Whatever a pin says, a proposal not built on the head can't be accepted (the hub refuses it).
  if (viewing && opts.headRevision && !(viewing.parents ?? []).includes(opts.headRevision)) {
    stale = true;
    movedByMe = false;
    blocksAccept = true;
    if (!staleWords || !pinFor || pinFor.pinned_state !== "proposed") staleWords = "The file changed since this was proposed";
  }
  let words: string;
  let head: string;
  if (viewing) {
    head = `Rev ${viewing.seq} is proposed`;
    const cs = viewing.change_set_summary;
    words = cs?.headline ? cs.headline : viewing.summary;
    if (cs && cs.conflict_count > 0) words += `. ${plural(cs.conflict_count, "cell is one you edited", "cells are ones you edited")}.`;
  } else {
    head = count === 1 ? "A proposal waits" : `${count} proposals wait`;
    words = "";
  }
  const own = viewing ? sameActor(viewing.actor, opts.me) : false;
  const refused = stale && (blocksAccept || !!viewing);
  const headSeq = opts.headSeq;
  const keepWords = viewing && refused ? (mine || headSeq === undefined ? "Keep mine" : `Keep rev ${headSeq}`) : "";
  const askAgain = viewing && refused ? (headSeq !== undefined ? `Propose rev ${viewing.seq}'s changes again on rev ${headSeq}.` : `Propose rev ${viewing.seq}'s changes again on the latest revision.`) : "";
  return { show: true, head, words, revision: viewing, stale, movedByMe, staleWords, canAccept: !!viewing && !own && !blocksAccept && !refused, keepWords, askAgain };
}

/**
 * What "Keep mine" sends (section 18, gap 8): `supersede` by the member's own revision where the record can take it,
 * else `reject` (the proposal gave way: worked out from the record, a proposal rejected after its base moved).
 */
export function planKeepMine(revision: DeliverableRevisionRecord, supersededBy?: string): CommandPlan<ResolveProposalArgs> {
  // Only a later committed revision that names the proposal among its parents (a merge of it) can supersede it.
  return supersededBy ? planResolveProposal(revision, "supersede", supersededBy) : planResolveProposal(revision, "reject");
}

// ---------------------------------------------------------------------------------------------------- compare

/** One change Compare walks (10): where it is, in words, and what happened there. */
export interface CompareChange {
  selector: DeliverableSelector | null;
  where: string;
  /** "changed", "added", "removed", "moved", "renamed" or "follow". */
  how: string;
}

/** The one line for two revisions whose bytes differ when nothing said where: never "No differences" over them. */
export const WHOLE_FILE_CHANGE: CompareChange = { selector: null, where: "Whole file", how: "changed" };

/**
 * The changes of a proposal or a revision, from its change set (`change_set_summary.selectors`), real ones first; a
 * set that only counts them is one line per count. Empty: "No differences" stands in the stepper's place.
 */
export function compareChanges(revision: DeliverableRevisionRecord | null): CompareChange[] {
  const cs = revision?.change_set_summary;
  if (!cs) return [];
  const listed = (cs.selectors ?? []).map((sel) => ({ selector: sel, where: describeSelector(sel), how: "changed" }));
  if (listed.length > 0) return listed;
  return cs.changed_count > 0 ? [{ selector: null, where: cs.headline, how: "changed" }] : [];
}

/**
 * What Compare's stepper walks, agreed with what Compare shows beside it (10): an adapter's own diff of exactly these
 * two sides when it said one with changes (Office's "What changed"; parts that differ with no content change are one
 * whole-file line there, `officeCompareChanges`), else the change set's; an adapter that found none ("No changes"),
 * with no change set either, is "No differences", as its summary says. Said by no one: two revisions whose bytes
 * differ are one line for the whole file, and the same bytes are "No differences". So the stepper never says "No
 * differences" beside a summary of changes, nor over two revisions that differ.
 */
export function reconcileCompareChanges(
  fromSet: readonly CompareChange[],
  fromAdapter: readonly CompareChange[] | null,
  before: Pick<DeliverableRevisionRecord, "sha256"> | null,
  after: Pick<DeliverableRevisionRecord, "sha256"> | null,
): readonly CompareChange[] {
  if (fromAdapter && fromAdapter.length > 0) return fromAdapter;
  if (fromSet.length > 0 || fromAdapter) return fromSet;
  return before?.sha256 && after?.sha256 && before.sha256 !== after.sha256 ? [WHOLE_FILE_CHANGE] : fromSet;
}

/** The stepper's words: "1 of 3", or "No differences". */
export function stepperWords(at: number, total: number): string {
  return total === 0 ? "No differences" : `${Math.min(Math.max(at, 0), total - 1) + 1} of ${total}`;
}

export function planResolveProposal(revision: DeliverableRevisionRecord, decision: ProposalDecision, supersededBy?: string): CommandPlan<ResolveProposalArgs> {
  if (revision.state !== "proposed") return { ok: false, error: "This revision isn't a proposal" };
  if (decision === "supersede" && !supersededBy) return { ok: false, error: "Supersede needs the revision that replaces it" };
  const args: ResolveProposalArgs = { revision: revision.id, decision };
  // `superseded_by` goes with `supersede` alone: the hub refuses it on accept or reject.
  if (decision === "supersede" && supersededBy) args.superseded_by = supersededBy;
  return { ok: true, command: DELIVERABLE_COMMANDS.resolveProposal, args };
}

/**
 * The member's own revision that can supersede a proposal (section 18, gap 8): a later committed revision that names
 * it among its parents. None: Keep mine sends `reject`.
 */
export function supersederOf(proposal: DeliverableRevisionRecord | null, revisions: readonly DeliverableRevisionRecord[]): string | undefined {
  if (!proposal) return undefined;
  return revisions.find((r) => r.state === "committed" && r.seq > proposal.seq && (r.parents ?? []).includes(proposal.id))?.id;
}

// ------------------------------------------------------------------------------------------ drawn ahead of the hub

/**
 * A note change drawn at once (0ms), ahead of the hub (Wave E2): a draft added, a draft's edit, a note resolved or
 * reopened, drafts sent, replies sent. Each is drawn over what was read (`applyNoteOps`) from the moment it is made; a
 * refusal takes it back (dropped), and once the hub took it (`settled`, when) it stays drawn until a read shows it
 * (`pendingNoteOps`), so a read asked before the change landed never draws the old state back. One the reads never
 * come to show (someone else changed the note since) goes `NOTE_OPS_KEEP_MS` after the hub took it.
 */
export type NoteOp =
  | { kind: "add"; key: number; note: DeliverableNoteRecord; real?: string; settled?: number }
  | { kind: "patch"; key: number; note: string; fields: NotePatch; settled?: number }
  | { kind: "replies"; key: number; note: string; replies: DeliverableNoteReply[]; had: number; settled?: number };

/** What a patch draws over a note: a field set to `undefined` is taken off (a reopened note's `resolved_by`). */
export type NotePatch = Partial<Pick<DeliverableNoteRecord, "body" | "voice" | "files" | "stored" | "refs" | "status" | "resolved_at" | "resolved_by" | "batch_state" | "sent_at">>;

/** How long a change the hub took stays drawn while no read shows it. */
export const NOTE_OPS_KEEP_MS = 10_000;

/** A draft added here that the hub has not named yet: `opt:dnt:…`. */
export const OPTIMISTIC_NOTE = "opt:dnt:";
export const isOptimisticNote = (id: string | null | undefined): boolean => !!id && id.startsWith(OPTIMISTIC_NOTE);

/**
 * A draft whose add the hub took without naming it (a sink that answers no id): no change made on it before a read
 * names it can reach it, so that change is refused here in these words, never sent with its `opt:dnt:` id.
 */
export const NOTE_UNNAMED = "That note is still being saved. Try again in a moment.";

/**
 * The note id the hub gave a `deliverable.note_add`, or null when it said none: the hub's own answer
 * (`{ kind: "deliverable", deliverable: { op: "note", note: "dnt_…", … } }`, `record/src/reduce/deliverable.rs::note_out`)
 * first, then a local sink's (`{ row: { id } }`, `{ note: { id } }`, `{ id }`).
 */
export function createdNoteId(out: unknown): string | null {
  const o = out as { deliverable?: { note?: unknown } | unknown; row?: { id?: unknown }; note?: { id?: unknown }; id?: unknown } | null | undefined;
  const d = o?.deliverable;
  const hubs = d && typeof d === "object" ? (d as { note?: unknown }).note : undefined;
  for (const v of [hubs, o?.row?.id, o?.note?.id, o?.id]) if (typeof v === "string" && v && !isOptimisticNote(v)) return v;
  return null;
}

/** What a note or a reply drawn ahead of the hub shows of what it carries: each file as it is, each reference by title. */
export interface NoteShown {
  stored: readonly NoteStoredFile[];
  refs: readonly NoteResolvedRef[];
}

/** The `files`, `stored` and `refs` a note drawn ahead of the hub carries: only those sent, as `shown` says them. */
export function shownCarried(c: Partial<NoteCarried> | null | undefined, shown?: Partial<NoteShown> | null, had?: Pick<DeliverableNoteRecord, "stored" | "refs"> | null): Pick<DeliverableNoteRecord, "files" | "stored" | "refs"> {
  const t = tidy(c);
  const out: Pick<DeliverableNoteRecord, "files" | "stored" | "refs"> = {};
  if (c?.files) {
    const known = [...(shown?.stored ?? []), ...(had?.stored ?? [])];
    out.files = t.files;
    out.stored = t.files.map((id) => known.find((s) => s.id === id)).filter((s): s is NoteStoredFile => !!s);
  }
  if (c?.refs) {
    const known = [...(shown?.refs ?? []), ...(had?.refs ?? [])];
    out.refs = t.refs.map((r) => known.find((k) => k.kind === r.kind && k.id === r.id) ?? { kind: r.kind, id: r.id, title: "" });
  }
  return out;
}

/** A draft added here, as the rail draws it before the hub has it. */
export function optimisticDraft(o: {
  id: string;
  deliverable: DeliverableId;
  revision: DeliverableRevisionId;
  selector: DeliverableSelector;
  body: string;
  author: Actor;
  voice?: boolean;
  carried?: Partial<NoteCarried> | null;
  shown?: Partial<NoteShown> | null;
  at: number;
}): DeliverableNoteRecord {
  const carried = carriedArgs(o.carried);
  return {
    id: o.id,
    deliverable: o.deliverable,
    revision: o.revision,
    selector: o.selector,
    // As the hub keeps it (`proto/src/deliverable.rs::note_body`): trimmed, so a read of it matches it.
    body: o.body.trim(),
    author: o.author,
    ...(o.voice ? { voice: true } : {}),
    status: "open",
    batch_state: "draft",
    remap_state: "exact",
    created_at: o.at,
    updated_at: o.at,
    rev: 0,
    created_rev: 0,
    ...shownCarried({ ...(carried.files ? { files: carried.files } : {}), ...(carried.refs ? { refs: carried.refs } : {}) }, o.shown),
  } as DeliverableNoteRecord;
}

/** A note with a patch drawn over it: `undefined` takes a field off. */
function patched(n: DeliverableNoteRecord, f: NotePatch): DeliverableNoteRecord {
  const out = { ...n, ...f } as DeliverableNoteRecord & Record<string, unknown>;
  for (const [k, v] of Object.entries(f)) if (v === undefined) delete out[k];
  return out;
}

/** How many replies a read says a note has. */
export const replyCountOf = (n: Pick<DeliverableNoteRecord, "replies" | "reply_count">): number => n.replies?.length ?? n.reply_count ?? 0;

/** The notes as read, with every change still drawn ahead of the hub over them, in the order they were made. */
export function applyNoteOps(notes: readonly DeliverableNoteRecord[], ops: readonly NoteOp[]): DeliverableNoteRecord[] {
  if (!ops.length) return notes as DeliverableNoteRecord[];
  const out = notes.slice();
  const at = new Map(out.map((n, i) => [n.id, i]));
  for (const op of ops) {
    if (op.kind === "add") {
      const id = op.real ?? op.note.id;
      if (at.has(id)) continue;
      at.set(id, out.length);
      out.push(op.real ? { ...op.note, id } : op.note);
      continue;
    }
    const i = at.get(op.note);
    if (i === undefined) continue;
    const n = out[i]!;
    if (op.kind === "patch") out[i] = patched(n, op.fields);
    // A read that beat the batch's answer shows them already: never drawn twice.
    else if (op.replies.length && replyCountOf(n) < op.had + op.replies.length) out[i] = { ...n, replies: [...(n.replies ?? []), ...op.replies], reply_count: replyCountOf(n) + op.replies.length };
  }
  return out;
}

const sameIds = (a: readonly { id: string }[] | readonly string[] | undefined, b: readonly { id: string }[] | readonly string[] | undefined) => {
  const ids = (x: typeof a) => [...(x ?? [])].map((v: string | { id: string }) => (typeof v === "string" ? v : v.id));
  const x = ids(a);
  const y = ids(b);
  return x.length === y.length && x.every((v, i) => v === y[i]);
};

/** Whether a read shows a change: its draft named, its fields as patched, its replies in. */
export function readShows(notes: readonly DeliverableNoteRecord[], op: NoteOp): boolean {
  if (op.kind === "add") {
    if (op.real) return notes.some((n) => n.id === op.real);
    // A hub that named none: the draft read back by its author, words and place.
    const want = op.note;
    // The hub trims a note's words: dictation's trailing space or newline never keeps the draft drawn beside it.
    return notes.some((n) => !isOptimisticNote(n.id) && n.body.trim() === want.body.trim() && sameActor(n.author, want.author) && selectorKey(n.selector) === selectorKey(want.selector));
  }
  const n = notes.find((x) => x.id === op.note);
  if (!n) return false;
  if (op.kind === "replies") return replyCountOf(n) >= op.had + op.replies.length;
  const f = op.fields;
  if ("body" in f && n.body.trim() !== (f.body ?? "").trim()) return false;
  if ("voice" in f && !!n.voice !== !!f.voice) return false;
  if ("status" in f && n.status !== f.status) return false;
  if ("batch_state" in f && n.batch_state !== f.batch_state) return false;
  if ("files" in f && !sameIds(n.files, f.files)) return false;
  if ("refs" in f && !sameIds(n.refs, f.refs)) return false;
  return true;
}

/**
 * The changes still to draw over `notes`: every one the hub has not answered, and each it took until a read shows it
 * (or `NOTE_OPS_KEEP_MS` after it was taken). A change on a note that is nowhere any more (not read, not added here)
 * goes once the hub took it.
 */
export function pendingNoteOps(notes: readonly DeliverableNoteRecord[], ops: readonly NoteOp[], now: number): NoteOp[] {
  const drawn = new Set(applyNoteOps(notes, ops.filter((o) => o.kind === "add")).map((n) => n.id));
  return ops.filter((op) => {
    if (op.settled === undefined) return true;
    if (now - op.settled >= NOTE_OPS_KEEP_MS) return false;
    if (op.kind !== "add" && !drawn.has(op.note)) return false;
    return !readShows(notes, op);
  });
}

/** A draft the hub named (`from` its `opt:dnt:` id `to` its own): every change drawn on it follows. */
export function renameNoteOps(ops: readonly NoteOp[], from: string, to: string): NoteOp[] {
  return ops.map((op) => (op.kind === "add" ? (op.note.id === from ? { ...op, real: to } : op) : op.note === from ? { ...op, note: to } : op));
}

/**
 * A patch made now takes the same fields off the earlier patches on that note: the newest press wins (Resolve, then
 * Reopen, reads Open), and an older one a read shows later never draws its state back over the newer.
 */
export function supersedeNoteOps(ops: readonly NoteOp[], note: string, fields: NotePatch): NoteOp[] {
  const keys = Object.keys(fields);
  return ops.map((op) => {
    if (op.kind !== "patch" || op.note !== note) return op;
    const left = Object.fromEntries(Object.entries(op.fields).filter(([k]) => !keys.includes(k))) as NotePatch;
    return Object.keys(left).length === Object.keys(op.fields).length ? op : { ...op, fields: left };
  });
}

/** Resolve or Reopen as drawn at once: resolved by the member now, or open with no one's resolve left on it. */
export function statusPatch(status: "open" | "resolved", me: Actor | null | undefined, at: number): NotePatch {
  return status === "resolved" ? { status, resolved_at: at, ...(me ? { resolved_by: me } : { resolved_by: undefined }) } : { status, resolved_at: undefined, resolved_by: undefined };
}

/** A reply that went in a batch, as its note's thread draws it before the hub reads it back. */
export function optimisticReply(r: NoteBatchReplyArgs, me: Actor, at: number, attached?: { stored?: readonly NoteStoredFile[]; refs?: readonly NoteResolvedRef[] } | null): DeliverableNoteReply {
  return {
    author: me,
    body: r.body,
    at,
    ...(r.voice ? { voice: true } : {}),
    ...shownCarried({ ...(r.files?.length ? { files: r.files } : {}), ...(r.refs?.length ? { refs: r.refs } : {}) }, attached ?? null),
  };
}
