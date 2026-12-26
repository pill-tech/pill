// Notes (DELIVERABLES_UNIFIED_SPEC 8): a rail beside the file from 720px of surface, a sheet over its foot under it.
// One column: the head ("Open 3 | Resolved 1", Hide), then "Ready to send" (the member's edits not yet returned, their
// drafts and the replies that wait, always first), then the sent notes, and at the foot, pinned, the field a note is
// written in, with its target chip (`Whole file`, `at 0:12`, `Sales!B3`; `×` lets go of an anchor) and the kind's hint.
// What waits leaves with the foot's one send (`PendingTray`, "Send updates to thread"), never from here. Every field
// here (a new note, a reply, a draft's edit) is typed or spoken: the app's mic beside it puts the words at the cursor
// (`DeliverableMic`, Open point 12). Words spoken into a field go marked, never signed (`voice` on the note or reply:
// the hub tells the thread "(dictated)"): a sent note or reply shows the quiet Dictated mark under its words (the
// asks' `DictatedNote`), and one still waiting here shows the waveform alone beside "You, not sent".
//
// Spoken as the composer takes words (waves/active #32206): while a field's mic records or writes down, the live
// waveform bar has the field's row (`.vcb-rec`), the field, its chips and its buttons kept mounted under it; nothing is
// sent from under it, and Escape is the recording's first, never Notes' or the surface's. On a deliverable the hub
// keeps (`attachmentsEnabled`), each field also carries files and references (`NoteAttach.tsx`): Attach beside the mic,
// a drop or a paste on the field, a chip for each above its buttons; a note or a reply may then go with no words, and
// what it carried reads back under it. A bridged file (an ask's answer, a thread's draft) has no Attach.

import { For, Show, createEffect, createMemo, createSignal, flush, merge, onCleanup, untrack } from "solid-js";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Ic, ago, now } from "../../ui";
import { NOTE_BADGE_WORDS, describeSelector, noteBodyError, noteSelectorFor, type Actor, type DeliverableNoteRecord, type DeliverableSelector } from "../types";
import { anchorWords, carriedOf, carriesAny, lostLine, noteRow, noteThreadStatus, queuedReplyWords, regionWord, threadActions, type NoteCarried, type NoteShown, type NotesFilter, type QueuedReplies, type UnreturnedEditsSummary } from "./notesModel";
import { composing } from "../../shell/inlineRename";
import { insertAt } from "../../dictation/insert";
import { DictatedMark, DictatedNote } from "../../dictation/DictatedBadge";
import { DeliverableMic, DeliverableVoiceBar, DeliverableVoiceNotice, hasDeliverableMic, useDeliverableVoice, type DeliverableVoiceHost, type SpokenFromFile } from "../mic";
import type { QueuedAttached, ReplyAttached } from "../replyQueue";
import {
  attachedNow,
  attachedOf,
  canSendNote,
  carriedFrom,
  clearNote,
  dropSent,
  FAILED_FIRST,
  failedNow,
  failedOf,
  goingNow,
  moveNote,
  goingOf,
  hasNoteAttach,
  heldFiles,
  heldRefs,
  noteSlot,
  seedNote,
  sendWord,
  storedOf,
  type NoteHeld,
} from "./noteAttach";
import { NoteChips, NoteClip, NotePicker, NoteSaved, useNoteZone } from "./NoteAttach";
import { Refused, type Refusal } from "./Refused";
import "./notes-rail.css";

export interface NotesOverlayProps {
  /** The sent notes the filter shows (drafts are passed apart, as `drafts`). */
  notes: readonly DeliverableNoteRecord[];
  /**
   * Every note of the file, whatever the filter shows: a reply that waits on a resolved note is listed in "Ready to send"
   * while Open is chosen. Left out: `notes`.
   */
  allNotes?: readonly DeliverableNoteRecord[];
  /** The member's own unsent drafts: "Ready to send". */
  drafts?: readonly DeliverableNoteRecord[];
  /** Replies the member wrote that wait for Send (8.3). */
  replies?: QueuedReplies;
  /** The notes whose waiting reply was spoken. */
  spokenReplies?: ReadonlySet<string>;
  /** The resolved notes whose waiting reply opens them again (`Reply & reopen`). */
  reopenReplies?: ReadonlySet<string>;
  /** A revision's number by its id: each card's origin `Rev N` token. */
  revisionSeq?: (id: string) => number | undefined;
  openCount: number;
  resolvedCount: number;
  numbers: Map<string, number>;
  /** Each card's label (`cardLabels`): the place's number, lettered where notes share it; else the bare number. */
  labels?: Map<string, string>;
  filter: NotesFilter;
  onFilter: (f: NotesFilter) => void;
  selectedNoteId: string | null;
  onSelect: (id: string) => void;
  /** Resolve or reopen a sent note: written at once, it wakes no one (7.4). Rejects with why when refused. */
  onStatus?: (note: DeliverableNoteRecord, status: "open" | "resolved") => Promise<unknown>;
  /**
   * Writes, changes (`body`: Edit) or drops (`null`: Remove) a reply that waits; `voice`: its words were spoken;
   * `reopen`: the note is resolved and the reply opens it again; `attached`: the files and references it carries.
   */
  onReply?: (note: DeliverableNoteRecord, body: string | null, voice?: boolean, reopen?: boolean, attached?: ReplyAttached) => void;
  /** What the replies that wait carry besides their words. */
  replyAttached?: QueuedAttached;
  /** The revision on the canvas: relocated places show as the canvas draws them. */
  viewingRevision?: string;
  /** Its number, for "Its place is not in rev 4." */
  viewingSeq?: number;
  /** Who wrote a note or a reply, in words (the host knows members' and threads' names). */
  authorName?: (actor: Actor) => string;
  /** The anchor a new note goes on; null for the whole file. */
  selection?: DeliverableSelector | null;
  /** Lets go of the anchor: the next note is on the whole file (`×` on the target chip). */
  onClearSelection?: () => void;
  /** What makes an anchor in this kind of file (`notesHint`), under the field. */
  hint?: string;
  /** The member's edits the thread has not been sent yet: their line in "Ready to send". */
  edits?: UnreturnedEditsSummary | null;
  /** Marks those edits seen without sending them (the member edited for themselves). */
  onDismissEdits?: () => void;
  /** Notes can be written and drafts changed here. */
  writable?: boolean;
  /** A phone's sheet: the field is two lines, so what is ready to send stays in view above it (`#19158` V3). */
  compact?: boolean;
  /**
   * `voice`: words were spoken into the field (the app's mic) since it was last empty. `carried`: the files and
   * references it carries (left out where none can go).
   */
  onAdd?: (body: string, voice: boolean, carried?: NoteCarried, shown?: NoteShown) => Promise<unknown>;
  /**
   * `voice`: the words saved are spoken ones (a draft that was spoken keeps its mark unless emptied and retyped).
   * `carried`: the draft's files and references as the member left them (left out: as they were).
   */
  onEdit?: (note: DeliverableNoteRecord, body: string, voice: boolean, carried?: NoteCarried, shown?: NoteShown) => Promise<unknown>;
  onDiscard?: (note: DeliverableNoteRecord) => Promise<unknown>;
  /**
   * Drafts added a moment ago that the hub has named since (`opt:dnt:` id to its own): a draft's edit opened before it
   * was named stays open on it.
   */
  renamed?: ReadonlyMap<string, string>;
  onHide?: () => void;
  /** Where the words a mic writes down are spoken from: the file's thread and project (and what Attach offers). */
  spokenFrom?: SpokenFromFile;
  /** The deliverable the notes are on: what its fields' attachments are kept under. */
  deliverableId?: string;
  /** Files and references may go on its notes and replies: a deliverable the hub keeps, never a bridged file. */
  attachmentsEnabled?: boolean;
}

/** A field's Attach: what it said last, whether its window is open, and where files and references drop on it. */
type AttachKit = {
  slot: () => string;
  /** The thread the field's references are resolved against (a reply's: its note's). */
  thread: () => string | null;
  said: () => string;
  setSaid: (w: string) => void;
  picking: () => boolean;
  setPicking: (open: boolean) => void;
  zone: ReturnType<typeof useNoteZone>;
};

const words = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** Every field here that sends (a new note, a reply, a draft's edit) sends on Cmd/Ctrl+Enter, said to assistive tech. */
const SUBMIT_KEYS = "Meta+Enter Control+Enter";

let made = 0;

export function NotesOverlay(props: NotesOverlayProps) {
  const [body, setBody] = createSignal("");
  const [editing, setEditing] = createSignal<string | null>(null, { ownedWrite: true });
  const [editBody, setEditBody] = createSignal("");
  const [replying, setReplying] = createSignal<string | null>(null, { ownedWrite: true });
  const [replyBody, setReplyBody] = createSignal("");
  /** The reply being written reopens its resolved note (`Reply & reopen`). */
  const [replyReopens, setReplyReopens] = createSignal(false);
  // Whether words were spoken into each field since it was last empty (the composer's rule): emptied, it is typed again.
  const [addSpoken, setAddSpoken] = createSignal(false);
  const [editSpoken, setEditSpoken] = createSignal(false);
  const [replySpoken, setReplySpoken] = createSignal(false);
  const typed = (v: string, spoken: (on: boolean) => void) => !v.trim() && spoken(false);
  /** The last change that did not go: over the field until the next one, or Dismiss. */
  const [error, setError] = createSignal<Refusal | null>(null);
  const sent = () => props.notes.filter((n) => n.batch_state === "sent");
  const drafts = () => props.drafts ?? [];
  /**
   * A row's note, read live. Every read again hands over new objects for the same notes, so the rows are kept by id
   * (`keyed`) and each reads its note through this: what changed on it is drawn in place, and the field open in it keeps
   * its focus and caret.
   */
  const rowNote = (note: () => DeliverableNoteRecord): DeliverableNoteRecord => merge(note);
  /** The `opt:dnt:` id each note added here was first drawn by, by the id the hub gave it (`renamed`, turned round). */
  const firstIds = createMemo(() => new Map([...(props.renamed ?? [])].map(([first, id]) => [id, first] as const)));
  /** What a note's row is kept by: the id it was first drawn by, so the hub naming it never draws its row anew. */
  const rowKey = (id: string) => firstIds().get(id) ?? id;
  /**
   * Whether the field open (`editing`, `replying`) is this note's. By row, not by id: as the hub names the note, its row
   * has the new id a moment before the field follows it (the effect on `renamed`), and must not close in between.
   */
  const openOn = (open: string | null, id: string) => open !== null && rowKey(open) === rowKey(id);
  const noteOf = (id: string) => (props.allNotes ?? props.notes).find((n) => n.id === id);
  /**
   * The replies that wait on a note whose card is not in this list: listed in "Ready to send". One whose card is here
   * waits inside its card, under the thread it answers (Google Docs–style), never twice. One whose note is gone is not
   * listed. By id, so a row (and the reply being edited in it) stays as the notes are read again.
   */
  const waiting = (): string[] => [...(props.replies?.keys() ?? [])].filter((id) => !sent().some((n) => n.id === id) && noteOf(id) !== undefined);
  /** "Ready to send" stands over the sent notes: only then do they need a heading of their own under it (UX-44). */
  const ready = () => props.filter === "open" && (drafts().length > 0 || waiting().length > 0 || !!props.edits);
  /** Cmd/Ctrl+Enter sends what the field holds (never mid-composition): true when it was that key. */
  const submitKeys = (e: KeyboardEvent, submit: () => void): boolean => {
    if (e.key !== "Enter" || !(e.metaKey || e.ctrlKey) || composing(e)) return false;
    e.preventDefault();
    e.stopPropagation();
    submit();
    return true;
  };
  /**
   * Escape in a field closes the field alone, never the frame around Notes; an IME's Escape (a composition cancelled)
   * closes nothing (`composing`), and while the field's mic records, Escape is the recording's. With `submit`,
   * Cmd/Ctrl+Enter sends what the field holds (never mid-composition), the focus back as Escape puts it.
   */
  const escapeCloses = (e: KeyboardEvent, close: () => void, submit?: () => void, host?: DeliverableVoiceHost) => {
    if (host?.on()) return;
    if (submit && submitKeys(e, () => closeBack(e.currentTarget as HTMLElement, submit))) return;
    if (e.key !== "Escape" || composing(e)) return;
    e.preventDefault();
    e.stopPropagation();
    closeBack(e.currentTarget as HTMLElement, close);
  };
  let unhold: (() => void) | undefined;
  onCleanup(() => unhold?.());
  /**
   * A key that moves the focus may still be down: its repeats do nothing where the focus lands (a held Enter would open
   * again what it just sent, and type blank lines in it). Until another press: only a key held since then repeats before
   * one, so its keyup is never waited for (macOS drops it while Cmd is down).
   */
  const holdRepeats = () => {
    unhold?.();
    const onKey = (e: KeyboardEvent) => {
      if (!e.repeat) return unhold?.();
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("keydown", onKey, true);
    unhold = () => {
      window.removeEventListener("keydown", onKey, true);
      unhold = undefined;
    };
  };
  /**
   * Closes a card's field from the keyboard (Escape, Cancel, a send, a save), the focus back on the button that opens it
   * again (Reply, Edit), never let fall to the page. The button is brought into view: a long draft's words unfold as its
   * field goes, and push it down. A send that did not go leaves the field open, and the focus where it is.
   */
  const closeBack = (from: HTMLElement, close: () => void) => {
    const card = from.closest(".dlv-note");
    holdRepeats();
    close();
    flush();
    const opener = card?.querySelector<HTMLElement>(".dlv-link.is-primary");
    opener?.focus({ preventScroll: true });
    opener?.scrollIntoView({ block: "nearest" });
  };
  /**
   * Opens a card's field from its button. Pressed by a key (a click of `detail` 0), the focus goes into the field, as the
   * button is gone; a pointer's press leaves it alone, so a finger never raises the keyboard unasked.
   */
  const openInto = (e: MouseEvent, open: () => void, field: () => HTMLTextAreaElement | undefined) => {
    open();
    if (e.detail) return;
    holdRepeats();
    flush();
    const f = field();
    f?.focus();
    f?.closest(".dlv-compose")?.scrollIntoView({ block: "nearest" });
  };
  /** The send in a card's field (Reply, Save), pressed by a key: sent here, the focus back. A pointer's goes as the form's submit. */
  const sendBack = (e: MouseEvent & { currentTarget: HTMLElement }, submit: () => void) => {
    if (e.detail) return;
    e.preventDefault();
    closeBack(e.currentTarget, submit);
  };
  // The fields open now, for the mic to write into at their cursor: one new note, one reply and one edit at a time.
  let addField: HTMLTextAreaElement | undefined;
  let replyField: HTMLTextAreaElement | undefined;
  let editField: HTMLTextAreaElement | undefined;
  // Each field's id, and its name's, for its mic to be described by: Notes can show three "Speak" buttons at once (M4).
  // The name, not the field: a field's description reads the words in it.
  const uid = `dlv-notes-${(++made).toString(36)}`;
  const ids = { add: `${uid}-add`, reply: `${uid}-reply`, edit: `${uid}-edit` };
  type Field = keyof typeof ids;
  const NAMES: Record<Field, string> = { add: "Add a note", reply: "Reply", edit: "Edit note" };
  // Each field's own voice host: while its mic records or writes down, its bar has the field's row.
  const addVoice = useDeliverableVoice();
  const replyVoice = useDeliverableVoice();
  const editVoice = useDeliverableVoice();
  const voices: Record<Field, DeliverableVoiceHost> = { add: addVoice, reply: replyVoice, edit: editVoice };
  // Each field's count of edits, sends and closes: every rise puts away what its mic said last (why nothing came), so
  // the words typed are never written under it. Never on a timer: a status stays until the member moves on.
  const [hush, setHush] = createSignal<Record<Field, number>>({ add: 0, reply: 0, edit: 0 });
  const moved = (k: Field) => (setHush((h) => ({ ...h, [k]: h[k] + 1 })), voices[k].clearNotice());
  // The mic's own words land through the field's input handler too (`insertAt`): those are not the member's edit, and
  // leave what the mic says after them ("Kept as spoken") standing.
  let fromMic = false;
  const edited = (k: Field) => !fromMic && moved(k);
  /** A mic's row: laid out for it only where the app handed one in. */
  const micRow = () => ["dlv-row-actions", { "has-mic": hasDeliverableMic() }];
  /** The mic for a field: its words at the field's cursor, the field told and marked spoken, and the focus back in it. */
  const mic = (k: Field, field: () => HTMLTextAreaElement | undefined, set: (v: string) => void, spoken: (on: boolean) => void) => (
    <Show when={hasDeliverableMic()}>
      <span class="dlv-vh" id={`${ids[k]}-name`}>
        {NAMES[k]}
      </span>
      <DeliverableMic
        from={props.spokenFrom}
        describedBy={`${ids[k]}-name`}
        dismiss={hush()[k]}
        host={voices[k]}
        onText={(w) => {
          const f = field();
          if (!f) return;
          fromMic = true;
          try {
            set(insertAt(f, w));
          } finally {
            fromMic = false;
          }
          spoken(true);
          f.focus();
        }}
      />
    </Show>
  );
  /** A field taken over by its mic's bar: `vcb-rec` and the phase, the field and its buttons hidden under it. */
  const rec = (host: DeliverableVoiceHost) => ({ "vcb-rec": host.on() });
  const phaseOf = (host: DeliverableVoiceHost) => (host.on() ? host.phase() : undefined);

  // ----------------------------------------------------------------------------------------- what fields carry
  /** Files and references go on this file's notes: a deliverable the hub keeps, with the app's Attach handed in. */
  const attachOn = () => !!props.attachmentsEnabled && !!props.deliverableId && hasNoteAttach();
  const slotOf = (field: string) => noteSlot(props.deliverableId ?? "", field);
  const fileThread = () => props.spokenFrom?.thread ?? null;
  const kit = (slot: () => string, thread: () => string | null = fileThread): AttachKit => {
    const [said, setSaid] = createSignal("", { ownedWrite: true });
    const [picking, setPicking] = createSignal(false, { ownedWrite: true });
    const zone = useNoteZone({ slot, on: attachOn, thread, said: setSaid });
    return { slot, thread, said, setSaid, picking, setPicking, zone };
  };
  const addAtt = kit(() => slotOf("add"));
  // A reply goes out in the file's batch, told to the thread the batch tells: its references resolve against that
  // thread, as a new note's do, not against the thread the note was first written for.
  const replyAtt = kit(() => slotOf(`reply:${replying() ?? ""}`));
  const editAtt = kit(() => slotOf(`edit:${editing() ?? ""}`));
  // Gone (the file moved, Notes closed): a reply's or an edit's attachments go with it, what still goes up stops and
  // its previews are let go of. Add note's stay, as its words would.
  // Gone, a Save still on its way never closes the edit after it: the slot is the deliverable's, and the Notes drawn
  // next may have opened the same draft's edit again (what it carries would go with this one's close). Add note's
  // send still takes what went off its field, which outlives this.
  let gone = false;
  onCleanup(() => {
    gone = true;
    const e = editing();
    const r = replying();
    if (e) clearNote(slotOf(`edit:${e}`));
    if (r) clearNote(slotOf(`reply:${r}`));
  });
  /**
   * A field with a file that failed to go up waits: never sent without it. Says so on the field's line; true when it
   * may go.
   */
  const noFailed = (a: AttachKit, slot: string) => {
    if (!attachOn() || !failedNow(slot)) return true;
    a.setSaid(FAILED_FIRST);
    return false;
  };
  /** What a field sends of its attachments now; none where none can go. */
  const carriedNow = (slot: string): NoteCarried | undefined => (attachOn() ? carriedFrom(attachedNow(slot)) : undefined);
  /** A field's send is on: words or an attachment, no file still going up, its mic not recording. */
  const canSend = (words: string, a: AttachKit, host: DeliverableVoiceHost) =>
    !host.on() && canSendNote(words, attachOn() ? attachedOf(a.slot()) : null, attachOn() ? goingOf(a.slot()) : 0, attachOn() ? failedOf(a.slot()) : 0);
  const sendLabel = (word: string, a: AttachKit) => sendWord(word, attachOn() ? goingOf(a.slot()) : 0);
  /** The paperclip, beside the field's mic. */
  const clip = (a: AttachKit) => (
    <Show when={attachOn()}>
      <NoteClip onOpen={() => a.setPicking(true)} />
    </Show>
  );
  /** What a field's line says: what was not taken; while a file failed, that it waits on it (never once it is gone). */
  const saidOf = (a: AttachKit) => {
    const failed = attachOn() && failedOf(a.slot()) > 0;
    const said = a.said();
    if (failed) return said || FAILED_FIRST;
    return said === FAILED_FIRST ? "" : said;
  };
  /** The field's chips, above its buttons. */
  const chips = (a: AttachKit, back: () => HTMLElement | undefined) => (
    <Show when={attachOn()}>
      <NoteChips slot={a.slot()} said={saidOf(a)} back={back} />
    </Show>
  );
  /** The Attach window: outside the field's form, so Enter in its search never sends the note. */
  const picker = (a: AttachKit) => (
    <Show when={attachOn()}>
      <NotePicker slot={a.slot()} open={a.picking()} onOpenChange={a.setPicking} thread={a.thread()} project={props.spokenFrom?.project ?? null} said={a.setSaid} />
    </Show>
  );
  /** Where files and references drop and paste on a field. */
  const dropOn = (a: AttachKit) => ({
    onDragEnter: a.zone.onDragEnter,
    onDragOver: a.zone.onDragOver,
    onDragLeave: a.zone.onDragLeave,
    onDrop: a.zone.onDrop,
    onPaste: a.zone.onPaste,
  });
  const dragged = (a: AttachKit) => (a.zone.over() ? "" : undefined);
  /** What a note or a reply carried, read back under its words. */
  const saved = (n: { files?: readonly string[]; stored?: DeliverableNoteRecord["stored"]; refs?: DeliverableNoteRecord["refs"] } | undefined) => (
    <Show when={n && ((n.files?.length ?? 0) > 0 || (n.stored?.length ?? 0) > 0 || (n.refs?.length ?? 0) > 0)}>
      <NoteSaved files={n!.files} stored={n!.stored} refs={n!.refs} />
    </Show>
  );

  /** What a field's attachments show while its note is drawn ahead of the hub: each file as it is, each reference by title. */
  const shownOf = (h: NoteHeld | null): NoteShown | undefined => (h ? { stored: storedOf(h.files), refs: h.refs.map((r) => ({ kind: r.kind, id: r.id, title: r.title })) } : undefined);
  /** What a field carried, to put back in one: its previews were let go of as it went, so each is drawn from the hub's copy. */
  const again = (h: NoteHeld | null): NoteHeld => ({ files: (h?.files ?? []).map((f) => ({ ...f, thumbUrl: undefined })), refs: h?.refs ?? [] });
  /** Whether a field holds anything: words, a file (kept or on its way) or a reference. */
  const holds = (words: string, slot: string) => !!words.trim() || (attachOn() && (attachedNow(slot).files.length > 0 || attachedNow(slot).refs.length > 0 || goingNow(slot) > 0 || failedNow(slot) > 0));
  /**
   * Add note (Wave E2): the draft is in Ready to send at once, and the field is empty at once, ready for the next note
   * (nothing locks it while the hub answers). Refused, why is said, and the note's words, its mark and what it carried
   * come back into the field, only if the field is still empty: words written since are never written over.
   */
  const add = () => {
    // While the mic records or writes down, its bar has the keys: nothing is added from under it.
    const slot = slotOf("add");
    if (addVoice.on() || (attachOn() && goingNow(slot) > 0) || !noFailed(addAtt, slot)) return;
    const carried = carriedNow(slot);
    const err = noteBodyError(body(), carriesAny(carried));
    if (err) return void setError({ why: err });
    if (!props.onAdd) return;
    const spoken = addSpoken();
    const held = attachOn() ? attachedNow(slot) : null;
    const sending = body();
    moved("add");
    setError(null);
    const going = props.onAdd(sending, spoken, carried, shownOf(held));
    // What went with it is taken off the field; the field is empty for the next note.
    if (carried) dropSent(slot, carried);
    addAtt.setSaid("");
    setBody("");
    setAddSpoken(false);
    void going.catch((e: unknown) => {
      if (gone) return;
      setError({ what: "Note not added", why: words(e) });
      if (holds(body(), slot)) return;
      setBody(sending);
      setAddSpoken(spoken);
      if (held && (held.files.length || held.refs.length)) seedNote(slot, again(held));
    });
  };
  /** A draft's edit as its field holds it. */
  type Edit = { body: string; spoken: boolean; held: NoteHeld };
  /** Edits the hub refused while another draft's was open: each waits for its own draft's next Edit, never lost. */
  const unsaved = new Map<string, Edit>();
  const putEdit = (id: string, e: Edit) => {
    const was = editing();
    if (was && was !== id) clearNote(slotOf(`edit:${was}`));
    setEditBody(e.body);
    setEditSpoken(e.spoken);
    if (attachOn()) seedNote(slotOf(`edit:${id}`), e.held);
    editAtt.setSaid("");
    setEditing(id);
  };
  /**
   * An edit opened again on its own comes into view whole, its Save too: on a phone's half sheet the refusal takes some
   * of the list's little height. The focus stays where the member has it, or goes into the field where the button that
   * had it (the draft's Edit, after a save by key) goes as the field comes back.
   */
  const showEdit = (id: string, back: Edit) => {
    const had = document.activeElement;
    putEdit(id, back);
    flush();
    if (had && !had.isConnected) editField?.focus({ preventScroll: true });
    requestAnimationFrame(() => editField?.closest(".dlv-edit-compose")?.scrollIntoView({ block: "nearest" }));
  };
  /** Opens a draft's edit, with its words, its mark and what it carries (or those of an edit of it that was refused). */
  const openEdit = (n: DeliverableNoteRecord) => {
    const kept = unsaved.get(n.id);
    unsaved.delete(n.id);
    putEdit(n.id, kept ?? { body: n.body, spoken: !!n.voice, held: { files: heldFiles(n.files, n.stored), refs: heldRefs(n.refs) } });
  };
  const closeEdit = (n: DeliverableNoteRecord) => {
    clearNote(slotOf(`edit:${n.id}`));
    setEditing(null);
  };
  const save = (n: DeliverableNoteRecord) => {
    const slot = slotOf(`edit:${n.id}`);
    if (editVoice.on() || (attachOn() && goingNow(slot) > 0) || !noFailed(editAtt, slot)) return;
    const carried = carriedNow(slot);
    const err = noteBodyError(editBody(), carriesAny(carried ?? carriedOf(n)));
    if (err) return void setError({ why: err });
    if (!props.onEdit) return;
    // Saved at once (Wave E2): the draft shows the new words, and the edit closes. Refused, the draft is as it was, why
    // is said, and its edit opens again on what the member wrote. An edit open by then stays as it is: this draft's own
    // was opened on those words, another's keeps its field (these wait for this draft's next Edit).
    const held = attachOn() ? attachedNow(slot) : null;
    const spoken = editSpoken();
    const saving = editBody();
    moved("edit");
    setError(null);
    const going = props.onEdit(n, saving, spoken, carried, shownOf(held));
    closeEdit(n);
    void going.catch((e: unknown) => {
      if (gone) return;
      setError({ what: "Edit not saved", why: words(e) });
      const id = props.renamed?.get(n.id) ?? n.id;
      if (!drafts().some((d) => d.id === id)) return;
      const back: Edit = { body: saving, spoken, held: again(held) };
      if (editing() === null) showEdit(id, back);
      else if (editing() !== id) unsaved.set(id, back);
    });
  };
  /** Discard: the draft goes at once; refused, it is back and why is said. */
  const discardDraft = (n: DeliverableNoteRecord) => {
    if (!props.onDiscard) return;
    setError(null);
    void props.onDiscard(n).catch((e: unknown) => void (!gone && setError({ what: "Note not discarded", why: words(e) })));
  };
  /** Resolve or Reopen: in its other tab at once; refused, it is back and why is said here, beside it. */
  const toggleStatus = (n: DeliverableNoteRecord) => {
    if (!props.onStatus) return;
    const status = n.status === "resolved" ? "open" : "resolved";
    setError(null);
    void props.onStatus(n, status).catch((e: unknown) => void (!gone && setError({ what: status === "resolved" ? "Note not resolved" : "Note not reopened", why: words(e) })));
  };
  // A draft's edit, or a reply on a note just sent, opened before the hub named the note follows it to its own id, with
  // what the field carries.
  createEffect(
    () => props.renamed,
    (renamed) => {
      // Moved, not copied: its previews stay good, and a file still going up lands in the field that is open.
      const follow = (field: "edit" | "reply", was: string | null, set: (id: string) => void) => {
        const now = was ? renamed?.get(was) : undefined;
        if (!was || !now) return;
        moveNote(slotOf(`${field}:${was}`), slotOf(`${field}:${now}`));
        set(now);
      };
      follow("edit", editing(), setEditing);
      follow("reply", replying(), setReplying);
    },
    { defer: true },
  );
  /**
   * Opens the reply field on a note: `reopen` for a resolved one (`Reply & reopen`); `words`, `spoken` and `waiting` to
   * edit a reply that waits (what it carries seeded into the field).
   */
  const startReply = (n: DeliverableNoteRecord, reopen: boolean, words = "", spoken = false, waiting?: ReplyAttached) => {
    const was = replying();
    if (was && was !== n.id) clearNote(slotOf(`reply:${was}`));
    setReplyBody(words);
    setReplySpoken(spoken);
    setReplyReopens(reopen);
    if (attachOn()) {
      if (waiting) seedNote(slotOf(`reply:${n.id}`), { files: heldFiles(waiting.files, waiting.stored), refs: heldRefs(waiting.refs) });
      else clearNote(slotOf(`reply:${n.id}`));
    }
    replyAtt.setSaid("");
    setReplying(n.id);
  };
  const closeReply = (id: string) => {
    clearNote(slotOf(`reply:${id}`));
    setReplying(null);
  };
  const queueReply = (n: DeliverableNoteRecord) => {
    const slot = slotOf(`reply:${n.id}`);
    if (replyVoice.on() || (attachOn() && goingNow(slot) > 0) || !noFailed(replyAtt, slot)) return;
    const h = attachOn() ? attachedNow(slot) : null;
    const queued: ReplyAttached | undefined = h && (h.files.length || h.refs.length) ? { files: h.files.map((f) => f.id), stored: storedOf(h.files), refs: h.refs.map((r) => ({ kind: r.kind, id: r.id, title: r.title })) } : undefined;
    const err = noteBodyError(replyBody(), !!queued);
    if (err) return void setError({ why: err });
    props.onReply?.(n, replyBody(), replySpoken(), replyReopens() && n.status === "resolved", queued);
    moved("reply");
    closeReply(n.id);
    setReplyBody("");
    setReplySpoken(false);
    setReplyReopens(false);
  };
  const head = (n: DeliverableNoteRecord) => {
    const row = () => noteRow(n, props.numbers, props.viewingRevision);
    /** A place that is a word (`Area`, `Whole file`) stands beside who and when; a quote or a name has its own line. */
    const wordy = () => (n.selector.kind === "geometry" ? !!row().placeParts.name : n.selector.kind !== "whole");
    return (
      <button type="button" class={["dlv-note-head", { "is-sent": n.batch_state === "sent", "has-line": wordy() }]} aria-pressed={props.selectedNoteId === n.id ? "true" : "false"} onClick={() => props.onSelect(n.id)}>
        <span class={["dlv-num", { "is-draft": n.batch_state === "draft" }]}>{props.labels?.get(n.id) ?? row().number}</span>
        {/* Who and when lead a sent note; what it is on stands under them, a line of its own. */}
        <Show when={n.batch_state === "sent" && props.authorName}>
          <span class="dlv-note-who">{props.authorName!(n.author)}</span>
        </Show>
        <Show when={n.batch_state === "sent" && (n.sent_at ?? n.created_at)}>{(at) => <span class="dlv-tok-at">{ago(at(), now())}</span>}</Show>
        <span class={["dlv-place", { "is-lost": row().lost, "has-token": !!row().placeParts.token }]} title={row().place}>
          <Show when={row().placeParts.token} fallback={row().place}>
            <Show when={row().placeParts.name}>
              <span class="dlv-place-n">{row().placeParts.name}</span>
            </Show>
            <span class="dlv-place-t">{row().placeParts.name ? `, ${regionWord(row().placeParts.token).toLowerCase()}` : regionWord(row().placeParts.token)}</span>
          </Show>
        </span>
        {/* A sent note's Resolved is its status token (`Resolved by you`), never a second badge beside it. */}
        <Show when={row().badge !== "draft" && row().badge !== "none" && !(row().badge === "resolved" && n.batch_state === "sent")}>
          <span class={["dlv-badge", { "is-loud": row().lost }]}>{NOTE_BADGE_WORDS[row().badge as keyof typeof NOTE_BADGE_WORDS]}</span>
        </Show>
        {/* Its revision only where it is not the one in view: said on every note, it said nothing. */}
        <Show when={n.batch_state === "sent" && n.revision !== props.viewingRevision && props.revisionSeq?.(n.revision)}>
          {(seq) => <span class="dlv-tok dlv-note-rev">{`Rev ${seq()}`}</span>}
        </Show>
        <Show when={n.batch_state === "sent" && noteThreadStatus(n, props.authorName).words}>
          {(w) => (
            <span class={["dlv-tok", "dlv-note-status", `is-${noteThreadStatus(n, props.authorName).kind}`]}>
              {w()}
              <Show when={noteThreadStatus(n, props.authorName).kind === "resolved" && noteThreadStatus(n, props.authorName).at}>
                {(at) => <span class="dlv-tok-at"> {ago(at(), now())}</span>}
              </Show>
            </span>
          )}
        </Show>
      </button>
    );
  };

  /** The words of a reply that waits. */
  const waitingWords = (reply: string | undefined) => (
    <Show when={reply}>
      <p class="dlv-note-body">{reply}</p>
    </Show>
  );
  /** The reply being written on a note: in its card, or in "Ready to send" where its card is not in this list. */
  const replyComposer = (n: DeliverableNoteRecord) => (
    <>
      <form
        class={["dlv-compose", "dlv-reply-compose", rec(replyVoice)]}
        data-voice-phase={phaseOf(replyVoice)}
        data-drag={dragged(replyAtt)}
        {...dropOn(replyAtt)}
        onSubmit={(e) => {
          e.preventDefault();
          queueReply(n);
        }}
      >
        <textarea
          class="dlv-input"
          id={ids.reply}
          aria-label={replyReopens() ? "Reply and reopen" : "Reply"}
          aria-keyshortcuts={SUBMIT_KEYS}
          placeholder={replyReopens() && n.status === "resolved" ? "Reply and reopen…" : "Write a reply…"}
          rows={2}
          value={replyBody()}
          ref={(el) => (replyField = el)}
          onKeyDown={(e) => escapeCloses(e, () => closeReply(n.id), () => canSend(replyBody(), replyAtt, replyVoice) && queueReply(n), replyVoice)}
          onInput={(e) => (setReplyBody(e.currentTarget.value), typed(e.currentTarget.value, setReplySpoken), edited("reply"))}
        />
        {chips(replyAtt, () => replyField)}
        <div class={micRow()}>
          {clip(replyAtt)}
          {mic("reply", () => replyField, setReplyBody, setReplySpoken)}
          <span class="dlv-compose-end">
            <button type="button" class="dlv-link" onClick={(e) => (moved("reply"), e.detail ? closeReply(n.id) : closeBack(e.currentTarget, () => closeReply(n.id)))}>
              Cancel
            </button>
            <button type="submit" class="dlv-btn is-primary" disabled={!canSend(replyBody(), replyAtt, replyVoice)} onClick={(e) => sendBack(e, () => queueReply(n))}>
              {sendLabel(replyReopens() && n.status === "resolved" ? "Reply & reopen" : "Reply", replyAtt)}
            </button>
          </span>
        </div>
        <DeliverableVoiceBar host={replyVoice} field={() => replyField} />
        <DeliverableVoiceNotice host={replyVoice} class="dlv-vcw" />
      </form>
      {picker(replyAtt)}
    </>
  );

  return (
    <section class="dlv-notes-list" aria-label="Notes">
      <div class="dlv-notes-head">
        <SegmentedControl class="seg dlv-seg" aria-label="Show notes" value={props.filter} onValueChange={(v: string | null) => v && props.onFilter(v as NotesFilter)}>
          <SegmentedControlItem value="open">Open {props.openCount}</SegmentedControlItem>
          <SegmentedControlItem value="resolved">Resolved {props.resolvedCount}</SegmentedControlItem>
        </SegmentedControl>
        <Show when={props.onHide}>
          <button type="button" class="dlv-icon-btn dlv-notes-hide" aria-label="Hide notes" title="Hide notes" onClick={() => props.onHide?.()}>
            <Ic i="i-x" />
          </button>
        </Show>
      </div>

      <div class="dlv-notes-scroll">
        <Show when={ready()}>
          <section class="dlv-ready" aria-label="Ready to send">
            <h3 class="dlv-sec">Ready to send</h3>
            <ol class="dlv-note-rows">
              <Show when={props.edits}>
                {(ed) => (
                  <li class="dlv-note is-edits" data-edits="">
                    <div class="dlv-edits-line">
                      <span class="dlv-edits-word">{ed().headline}</span>
                      <span class="dlv-edits-count">{ed().editRevisionIds.length === 1 ? "1 save" : `${ed().editRevisionIds.length} saves`}</span>
                      <Show when={props.onDismissEdits}>
                        <button type="button" class="dlv-chip-x dlv-edits-x" aria-label="Dismiss edits notice" title="Dismiss edits notice" onClick={() => props.onDismissEdits?.()}>
                          <Ic i="i-x" />
                        </button>
                      </Show>
                    </div>
                  </li>
                )}
              </Show>
              <For each={drafts()} keyed={(d) => rowKey(d.id)}>
                {(note) => {
                  const n = rowNote(note);
                  return (
                    <li class={["dlv-note", "is-draft", { "is-selected": props.selectedNoteId === n.id }]} data-note={n.id}>
                      {head(n)}
                      <Show
                        when={openOn(editing(), n.id)}
                        fallback={
                          <>
                            <p class="dlv-note-by">
                              You, not sent
                              <Show when={n.voice}><DictatedMark /></Show>
                            </p>
                            <Show when={n.body}>
                              <p class="dlv-note-body">{n.body}</p>
                            </Show>
                            {saved(n)}
                            <Show when={props.writable}>
                              <div class="dlv-row-actions">
                                <button type="button" class="dlv-link is-primary" onClick={(e) => openInto(e, () => openEdit(n), () => editField)}>
                                  Edit
                                </button>
                                <button type="button" class="dlv-link" onClick={() => discardDraft(n)}>
                                  Discard
                                </button>
                              </div>
                            </Show>
                          </>
                        }
                      >
                        {/* The same composer as a reply's: the field, then Attach, the mic, Cancel and the primary Save at its end. */}
                        <form
                          class={["dlv-compose", "dlv-edit-compose", rec(editVoice)]}
                          data-voice-phase={phaseOf(editVoice)}
                          data-drag={dragged(editAtt)}
                          {...dropOn(editAtt)}
                          onSubmit={(e) => {
                            e.preventDefault();
                            save(n);
                          }}
                        >
                          <textarea
                            class="dlv-input"
                            id={ids.edit}
                            aria-label="Edit note"
                            aria-keyshortcuts={SUBMIT_KEYS}
                            placeholder="Edit note"
                            rows={3}
                            value={editBody()}
                            ref={(el) => (editField = el)}
                            onKeyDown={(e) => escapeCloses(e, () => closeEdit(n), () => canSend(editBody(), editAtt, editVoice) && save(n), editVoice)}
                            onInput={(e) => (setEditBody(e.currentTarget.value), typed(e.currentTarget.value, setEditSpoken), edited("edit"))}
                          />
                          {chips(editAtt, () => editField)}
                          <div class={micRow()}>
                            {clip(editAtt)}
                            {mic("edit", () => editField, setEditBody, setEditSpoken)}
                            {/* Cancel and Save, one pair at the end: wrapped together when a recording widens the mic. */}
                            <span class="dlv-compose-end">
                              <button type="button" class="dlv-link" onClick={(e) => (moved("edit"), e.detail ? closeEdit(n) : closeBack(e.currentTarget, () => closeEdit(n)))}>
                                Cancel
                              </button>
                              <button type="submit" class="dlv-btn is-primary" disabled={!canSend(editBody(), editAtt, editVoice)} onClick={(e) => sendBack(e, () => save(n))}>
                                {sendLabel("Save", editAtt)}
                              </button>
                            </span>
                          </div>
                          <DeliverableVoiceBar host={editVoice} field={() => editField} />
                          <DeliverableVoiceNotice host={editVoice} class="dlv-vcw" />
                        </form>
                        {picker(editAtt)}
                      </Show>
                    </li>
                  );
                }}
              </For>
              <For each={waiting()} keyed={rowKey}>
                {(id) => (
                  <Show when={noteOf(id())}>
                    {(note) => (
                      <li class={["dlv-note", "is-reply", { "is-selected": props.selectedNoteId === id() }]} data-note={id()} data-reply="waiting">
                        {head(note())}
                        <Show
                          when={openOn(replying(), id())}
                          fallback={
                            <>
                              <div class="dlv-replies">
                                <p class="dlv-note-by">
                                  {queuedReplyWords(!!props.reopenReplies?.has(id()))}
                                  <Show when={props.spokenReplies?.has(id())}>
                                    <DictatedMark />
                                  </Show>
                                </p>
                                {waitingWords(props.replies?.get(id()))}
                                {saved(props.replyAttached?.get(id()))}
                              </div>
                              <Show when={props.onReply}>
                                <div class="dlv-row-actions">
                                  <button
                                    type="button"
                                    class="dlv-link is-primary"
                                    onClick={(e) => openInto(e, () => startReply(note(), !!props.reopenReplies?.has(id()), props.replies?.get(id()) ?? "", !!props.spokenReplies?.has(id()), props.replyAttached?.get(id())), () => replyField)}
                                  >
                                    Edit
                                  </button>
                                  <button type="button" class="dlv-link" onClick={() => props.onReply?.(note(), null)}>
                                    Remove
                                  </button>
                                </div>
                              </Show>
                            </>
                          }
                        >
                          {/* Untracked: the note read again never draws the field anew under the member's cursor. */}
                          {untrack(() => replyComposer(rowNote(note)))}
                        </Show>
                      </li>
                    )}
                  </Show>
                )}
              </For>
            </ol>
          </section>
        </Show>

        <Show
          when={sent().length > 0}
          fallback={
            <Show when={!ready()}>
              <div class="dlv-empty">
                <Show when={props.filter === "resolved"} fallback={<p class="dlv-empty-t">No notes yet</p>}>
                  <p class="dlv-empty-t">No resolved notes</p>
                </Show>
              </div>
            </Show>
          }
        >
          <section aria-label={props.filter === "resolved" ? "Resolved" : "Open"}>
            {/* Alone, the list is what the tab above it says: no second "Open" under "Open 3". */}
            <Show when={ready()}>
              <h3 class="dlv-sec">{props.filter === "resolved" ? "Resolved" : "Open"}</h3>
            </Show>
            <ol class="dlv-note-rows">
              <For each={sent()} keyed={(d) => rowKey(d.id)}>
                {(note) => {
                  const n = rowNote(note);
                  const row = () => noteRow(n, props.numbers, props.viewingRevision);
                  return (
                    <li class={["dlv-note", { "is-selected": props.selectedNoteId === n.id }]} data-note={n.id} data-badge={row().badge}>
                      {head(n)}
                      <Show when={row().was}>
                        <p class="dlv-note-by">{row().was}</p>
                      </Show>
                      <Show when={row().lost}>
                        <p class="dlv-note-by">{lostLine(props.viewingSeq)}</p>
                      </Show>
                      <Show when={n.body}>
                        <p class="dlv-note-body">{n.body}</p>
                      </Show>
                      <DictatedNote when={!!n.voice} />
                      {saved(n)}
                      <Show
                        when={(n.replies?.length ?? 0) > 0}
                        fallback={
                          // Reads of many notes leave the replies out and say how many there are.
                          <Show when={(n.reply_count ?? 0) > 0}>
                            <p class="dlv-note-by">{n.reply_count === 1 ? "1 reply" : `${n.reply_count} replies`}</p>
                          </Show>
                        }
                      >
                        <ol class="dlv-replies dlv-thread" aria-label="Replies">
                          <For each={n.replies ?? []}>
                            {(r) => (
                              <li class="dlv-reply" data-by={r.author.kind === "thread" ? "agent" : "person"}>
                                <span class="dlv-note-by dlv-reply-by">
                                  <span class="dlv-tok dlv-who">{props.authorName ? props.authorName(r.author) : r.author.kind === "thread" ? "Agent" : "You"}</span>
                                  <Show when={r.at}>
                                    <span class="dlv-tok-at">{ago(r.at, now())}</span>
                                  </Show>
                                </span>
                                <Show when={r.body}>
                                  <span>{r.body}</span>
                                </Show>
                                <DictatedNote when={!!r.voice} />
                                {saved(r)}
                              </li>
                            )}
                          </For>
                        </ol>
                      </Show>
                      {/* The member's reply that waits for Send, inside the thread it answers, with its own Edit and Remove. */}
                      <Show when={!openOn(replying(), n.id) && props.replies?.has(n.id)}>
                        <div class="dlv-replies dlv-thread is-queued" data-reply="waiting">
                          <div class="dlv-reply is-queued">
                            <span class="dlv-note-by dlv-reply-by">
                              <span class="dlv-tok dlv-who">{queuedReplyWords(!!props.reopenReplies?.has(n.id))}</span>
                              <Show when={props.spokenReplies?.has(n.id)}>
                                <DictatedMark />
                              </Show>
                            </span>
                            <Show when={props.replies?.get(n.id)}>
                              <span>{props.replies?.get(n.id)}</span>
                            </Show>
                            {saved(props.replyAttached?.get(n.id))}
                          </div>
                          <div class="dlv-row-actions dlv-note-acts">
                            <button
                              type="button"
                              class="dlv-link is-primary"
                              onClick={(e) => openInto(e, () => startReply(n, !!props.reopenReplies?.has(n.id), props.replies?.get(n.id) ?? "", !!props.spokenReplies?.has(n.id), props.replyAttached?.get(n.id)), () => replyField)}
                            >
                              Edit
                            </button>
                            <button type="button" class="dlv-link" onClick={() => props.onReply?.(n, null)}>
                              Remove
                            </button>
                          </div>
                        </div>
                      </Show>
                      <Show when={openOn(replying(), n.id)}>
                        {replyComposer(n)}
                      </Show>
                      {/* The card's foot: Reply and Resolve on an open thread, Reply & reopen and Reopen on a resolved one. */}
                      <Show when={!openOn(replying(), n.id) && (props.onStatus || props.onReply)}>
                        <div class="dlv-row-actions dlv-note-acts">
                          <Show when={props.onReply && !props.replies?.has(n.id)}>
                            <button type="button" class="dlv-link is-primary" onClick={(e) => openInto(e, () => startReply(n, threadActions(n.status === "resolved" ? "resolved" : "open").reopens), () => replyField)}>
                              {threadActions(n.status === "resolved" ? "resolved" : "open").reply}
                            </button>
                          </Show>
                          <Show when={props.onStatus}>
                            <button type="button" class="dlv-link" onClick={() => toggleStatus(n)}>
                              {threadActions(n.status === "resolved" ? "resolved" : "open").toggle}
                            </button>
                          </Show>
                        </div>
                      </Show>
                    </li>
                  );
                }}
              </For>
            </ol>
          </section>
        </Show>
      </div>

      <Show when={error()}>
        {(e) => <Refused what={e().what} why={e().why} onDismiss={(keys) => (setError(null), keys && addField?.focus())} />}
      </Show>

      <Show when={props.writable && props.onAdd}>
        <form
          class={["dlv-compose", "dlv-notes-field", rec(addVoice)]}
          data-voice-phase={phaseOf(addVoice)}
          data-drag={dragged(addAtt)}
          {...dropOn(addAtt)}
          onSubmit={(e) => {
            e.preventDefault();
            add();
          }}
        >
          <div class="dlv-compose-at">
            <span class="dlv-chip dlv-target" data-anchor={props.selection?.kind ?? "whole"}>
              <span class="dlv-chip-text">{anchorWords(props.selection)}</span>
              <Show when={props.selection && props.selection.kind !== "whole" && props.onClearSelection}>
                <button type="button" class="dlv-chip-x" aria-label="Note the whole file instead" title="Whole file" onClick={() => props.onClearSelection?.()}>
                  <Ic i="i-x" />
                </button>
              </Show>
            </span>
            <Show when={props.hint}>
              <span class="dlv-compose-hint">{props.hint}</span>
            </Show>
          </div>
          {/* One borderless composer: the words, their chips, Attach, the mic and Add note in one soft container (a capsule
              on a phone); while the mic records, its bar has the container's row. */}
          <div class="dlv-compose-box">
            <textarea
              class="dlv-input"
              id={ids.add}
              aria-label={`Add a note, on ${anchorWords(props.selection)}`}
              aria-keyshortcuts={SUBMIT_KEYS}
              placeholder="Add a note"
              rows={props.compact ? 1 : 3}
              value={body()}
              ref={(el) => (addField = el)}
              onKeyDown={(e) => !addVoice.on() && submitKeys(e, () => canSend(body(), addAtt, addVoice) && add())}
              onInput={(e) => (setBody(e.currentTarget.value), typed(e.currentTarget.value, setAddSpoken), edited("add"))}
            />
            {chips(addAtt, () => addField)}
            <div class="dlv-compose-acts">
              {clip(addAtt)}
              {mic("add", () => addField, setBody, setAddSpoken)}
              <button type="submit" class="dlv-btn is-primary" disabled={!canSend(body(), addAtt, addVoice)}>
                {sendLabel("Add note", addAtt)}
              </button>
            </div>
            <DeliverableVoiceBar host={addVoice} field={() => addField} />
          </div>
          <DeliverableVoiceNotice host={addVoice} class="dlv-vcw" />
        </form>
        {picker(addAtt)}
      </Show>
    </section>
  );
}

/** A sent note's place on the canvas, for an adapter that only draws markers (the rail's own words are `noteRow`'s). */
export function notePlace(note: DeliverableNoteRecord, viewing?: string): string {
  return describeSelector(noteSelectorFor(note, viewing));
}
