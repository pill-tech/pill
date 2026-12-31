// What a deliverable's note fields carry besides their words: files and references (Add a note, a reply, a draft's
// edit), kept per field outside any surface, by the deliverable and the field (`noteSlot`: `add`, `reply:<note>`,
// `edit:<note>`), so moving the file between places (the Side Panel, Expanded, a phone's sheet) loses nothing. Files
// picked, dropped or pasted go up through the app's own upload, handed in before a file is drawn, with the rest of what needs the
// hub's line (`registerNoteAttach`, `noteAttachRegistry.tsx`): this module, and Notes, stay free of it, so they draw on
// the server, in a page of their own and in a test with a stand-in uploader. Each file on its way can be stopped; one
// that failed stays, with why, to be tried again or taken off; references go in once each. The limits are the hub's
// (`NOTE_FILES_MOST`, `NOTE_REFS_MOST`), said in a few words when reached, never silently cut.

import { createSignal, type Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { NOTE_FILES_MOST, NOTE_REFS_MOST, NOTE_UPLOADING, openKind, withRef } from "../../asks/noteWords";
import type { NoteRefArg, NoteRefKind, NoteResolvedRef, NoteStoredFile } from "../types";
import type { NoteCarried } from "./notesModel";
import { viewRefOffered, withoutViewRefs } from "../../attach/viewRef";
import { isPictureType, mimeOf } from "../adapters/routing";
import "../../i18n/catalogs/en/files";
import { t } from "../../i18n/t";

export { NOTE_FILES_MOST, NOTE_REFS_MOST, NOTE_UPLOADING };

/** A file uploaded for a field: the id the hub gave it, and what it is. `thumbUrl`: this page's own preview of it. */
export interface NoteFile {
  id: string;
  name: string;
  media_type: string;
  size: number;
  thumbUrl?: string;
}

/** A reference a field points at: its kind on the wire, its id and its title (for the chip). */
export interface NoteRef {
  kind: NoteRefKind;
  id: string;
  title: string;
}

/** One file on its way up, or one that failed. */
export interface NoteUpload {
  key: number;
  slot: string;
  file: File;
  name: string;
  mime: string;
  size: number;
  /** Bytes sent so far. */
  loaded: number;
  state: "up" | "failed";
  /** Why it failed, in plain words. */
  why: string;
  thumbUrl?: string;
  stop: AbortController;
}

/** What a field carries: its files uploaded and its references, in the order they were added. */
export interface NoteHeld {
  files: readonly NoteFile[];
  refs: readonly NoteRef[];
}

/** Uploads one file: resolves with what the hub kept of it, rejects with why (in plain words) or once `stopped`. */
export type NoteUploader = (file: File, o: { name: string; mime: string; onProgress: (sent: number) => void; stopped: () => boolean }) => Promise<{ id: string; name?: string; mime?: string }>;

/** The app's own parts a field's attachments need, handed in once, before a file is drawn (`noteAttachRegistry.tsx`). */
export interface NoteAttachHost {
  upload: NoteUploader;
  /**
   * The Attach window (`RefPicker`): files to upload, or a reference to point at. `thread` and `project`: the file's,
   * so it offers only what the hub lets that thread be handed. Drawn outside the field's form.
   */
  Picker(props: { draft: string; open: boolean; onOpenChange: (open: boolean) => void; thread?: string | null; project?: string | null; onPick: (r: NoteRef) => void; onFiles: (files: File[]) => void }): JSX.Element;
  /** Opens what a reference names. */
  open(kind: string, id: string): void;
  /** A reference's title as the app knows it now ("" when not known), and one to remember. */
  title(id: string): string;
  /** A reference's icon, a View's its own; left out, its kind's (`refIcon`). */
  Mark?(props: { kind: string; id: string; class?: string }): JSX.Element;
  remember(id: string, title: string): void;
  /** A kept file's own preview (a picture), read from the hub; null while read, or for anything else. */
  picture(id: Accessor<string>, mime: Accessor<string>, size: Accessor<number | null>): Accessor<string | null>;
  /** Downloads a kept file. */
  download(id: string, name: string): Promise<void>;
  /** The app's own drags (a thread, a task dragged from a list) dropped on a field. */
  drag: { carriesRef(e: DragEvent): boolean; carriesOurs(e: DragEvent): boolean; readRef(e: DragEvent): NoteRef | null; clearOwnDrag(): void };
}

let host: NoteAttachHost | null = null;
let uploader: NoteUploader | null = null;
const [hosted, setHosted] = createSignal(false, { ownedWrite: true });

/** Hands Notes the app's attachments; `null` takes them away again (tests). */
export function registerNoteAttach(h: NoteAttachHost | null): void {
  host = h;
  uploader = h?.upload ?? null;
  setHosted(!!h);
}

/** The app's attachments, where they were handed in. */
export function noteAttachHost(): NoteAttachHost | null {
  return host;
}

/** Whether the app handed attachments in: where none were, the fields are as they were without them. */
export function hasNoteAttach(): boolean {
  return hosted() || host !== null;
}

/** Puts a stand-in uploader in (a test), or the host's back (`null`). */
export function setNoteUploader(up: NoteUploader | null): void {
  uploader = up ?? host?.upload ?? null;
}

/** A field's key: the deliverable and the field (`add`, `reply:<note>`, `edit:<note>`). */
export function noteSlot(deliverable: string, field: string): string {
  return `${deliverable}\u0001${field}`;
}

// ------------------------------------------------------------------------------------------------------ the store

const NONE: NoteHeld = { files: [], refs: [] };
const [heldSig, setHeldSig] = createSignal<ReadonlyMap<string, NoteHeld>>(new Map(), { ownedWrite: true });
const [upSig, setUpSig] = createSignal<readonly NoteUpload[]>([], { ownedWrite: true });
// What was last written, read back at once (a signal read right after its write may still give the one before).
let heldNow: ReadonlyMap<string, NoteHeld> = new Map();
let upNow: readonly NoteUpload[] = [];
let made = 0;

const putHeld = (slot: string, next: NoteHeld | null) => {
  const m = new Map(heldNow);
  if (!next || (!next.files.length && !next.refs.length)) m.delete(slot);
  else m.set(slot, next);
  heldNow = m;
  setHeldSig(() => m);
};
const putUps = (next: readonly NoteUpload[]) => {
  upNow = next;
  setUpSig(() => next);
};
const revoke = (url: string | undefined) => {
  if (url && typeof URL !== "undefined" && typeof URL.revokeObjectURL === "function") URL.revokeObjectURL(url);
};

/** A picture larger than this has no preview while it goes up: the page never holds a large one whole for it. */
export const THUMB_MOST = 20 * 1024 * 1024;

/**
 * Whether a file shows itself as its preview: a picture of at most `THUMB_MOST`, never a CAD drawing (no browser draws
 * one) or an SVG (it would run as the app).
 */
export function previewsItself(mime: string, size: number): boolean {
  return isPictureType(mime) && mimeOf(mime) !== "image/svg+xml" && size <= THUMB_MOST;
}

/** What a field carries; read reactively. */
export function attachedOf(slot: string): NoteHeld {
  return heldSig().get(slot) ?? NONE;
}

/** What a field carries as last written (no tracking). */
export function attachedNow(slot: string): NoteHeld {
  return heldNow.get(slot) ?? NONE;
}

/** A field's files on their way or failed, in the order they began; read reactively. */
export function uploadsOf(slot: string): NoteUpload[] {
  return upSig().filter((u) => u.slot === slot);
}

/** A field's files on their way or failed, as last written (no tracking). */
export function uploadsNow(slot: string): NoteUpload[] {
  return upNow.filter((u) => u.slot === slot);
}

/** Said on a field whose send waits on a file that failed to go up: never sent without it. */
export const failedFirst = (): string => t("files.attach.failedFirst");

/** How many of a field's files failed to go up; read reactively. Its send waits while any did. */
export function failedOf(slot: string): number {
  return upSig().filter((u) => u.slot === slot && u.state === "failed").length;
}

/** As `failedOf`, as last written (no tracking). */
export function failedNow(slot: string): number {
  return upNow.filter((u) => u.slot === slot && u.state === "failed").length;
}

/** How many of a field's files are still going up; read reactively. Its send waits while any is. */
export function goingOf(slot: string): number {
  return upSig().filter((u) => u.slot === slot && u.state === "up").length;
}

/** As `goingOf`, as last written (no tracking). */
export function goingNow(slot: string): number {
  return upNow.filter((u) => u.slot === slot && u.state === "up").length;
}

/**
 * A field's words and what it holds as they go to the hub: as they are, but for a View attached while another hub was on
 * the line, said by its ID in the words on one that takes no reference to it.
 */
export function noteToSend(body: string, h: NoteHeld): { body: string; held: NoteHeld } {
  const said = withoutViewRefs(body, [...h.refs]);
  return { body: said.text, held: { files: h.files, refs: said.refs } };
}

/** What a field sends: its file ids and references, each once; never a View on a hub that would refuse the note for it. */
export function carriedFrom(h: NoteHeld): NoteCarried {
  const files: string[] = [];
  for (const f of h.files) if (f.id && !files.includes(f.id)) files.push(f.id);
  const refs: NoteRefArg[] = [];
  for (const r of withoutViewRefs("", [...h.refs]).refs) if (r.id && !refs.some((x) => x.kind === r.kind && x.id === r.id)) refs.push({ kind: r.kind, id: r.id });
  return { files, refs };
}

/**
 * Whether a field's send is on: words, or a file or a reference; and no file still on its way up, nor one that failed
 * (retried or taken off first: nothing is sent without it).
 */
export function canSendNote(body: string, h: Pick<NoteHeld, "files" | "refs"> | null | undefined, going = 0, failed = 0): boolean {
  if (going > 0 || failed > 0) return false;
  return body.trim() !== "" || (h?.files.length ?? 0) > 0 || (h?.refs.length ?? 0) > 0;
}

/** The send's words while a file is still going up ("Uploading…"), else its own. */
export function sendWord(word: string, going: number): string {
  return going > 0 ? NOTE_UPLOADING() : word;
}

/**
 * Why a reference can't go on a deliverable's note, as the hub would refuse it (`resolve_noted` on the file's thread):
 * the file's own thread is no reference of its own, and a file no thread made reads no routine and no board post. ""
 * when it can.
 */
export function noteRefRefused(r: { kind: string; id: string }, thread: string | null | undefined): string {
  if (thread && (r.kind === "thread" || r.kind === "discussion") && r.id === thread) return t("files.attach.ownThread");
  if (r.kind === "view" && !viewRefOffered()) return t("files.attach.noViews");
  if (!thread && r.kind === "routine") return t("files.attach.routineNeedsThread");
  if (!thread && r.kind === "board_post") return t("files.attach.postNeedsThread");
  return "";
}

/** Adds a reference to a field; says why not, in a few words, when it can't (`thread`: the file's). */
export function addNoteRef(slot: string, r: NoteRef, thread?: string | null): string {
  const refused = noteRefRefused(r, thread);
  if (refused) return refused;
  const h = attachedNow(slot);
  const got = withRef(h.refs as NoteRef[], r);
  if (got.list.length !== h.refs.length) putHeld(slot, { files: h.files, refs: got.list as NoteRef[] });
  return got.said;
}

/** Takes a reference off a field. */
export function removeNoteRef(slot: string, r: { kind: string; id: string }): void {
  const h = attachedNow(slot);
  if (!h.refs.some((x) => x.kind === r.kind && x.id === r.id)) return;
  putHeld(slot, { files: h.files, refs: h.refs.filter((x) => !(x.kind === r.kind && x.id === r.id)) });
}

/** Takes an uploaded file off a field (the hub keeps it; nothing points at it). */
export function removeNoteFile(slot: string, id: string): void {
  const h = attachedNow(slot);
  const gone = h.files.find((f) => f.id === id);
  if (!gone) return;
  putHeld(slot, { files: h.files.filter((f) => f.id !== id), refs: h.refs });
  revoke(gone.thumbUrl);
}

const change = (key: number, patch: Partial<NoteUpload>) => putUps(upNow.map((u) => (u.key === key ? { ...u, ...patch } : u)));

function dropUpload(key: number, keepThumb = false): void {
  const u = upNow.find((x) => x.key === key);
  if (!u) return;
  putUps(upNow.filter((x) => x.key !== key));
  if (!keepThumb) revoke(u.thumbUrl);
}

function run(key: number): void {
  const u = upNow.find((x) => x.key === key);
  if (!u) return;
  const stop = new AbortController();
  change(key, { stop, state: "up", why: "", loaded: 0 });
  const { file, name, mime, size } = u;
  const up = uploader;
  let going: Promise<{ id: string; name?: string; mime?: string }>;
  try {
    going = up ? up(file, { name, mime, onProgress: (sent) => void (!stop.signal.aborted && change(key, { loaded: Math.min(sent, size) })), stopped: () => stop.signal.aborted }) : Promise.reject(new Error(t("files.attach.attachingIsntAvailableHere")));
  } catch (e) {
    going = Promise.reject(e);
  }
  going.then(
    (kept) => {
      const still = upNow.find((x) => x.key === key);
      // Stopped, or taken off, after its last piece went: the hub keeps it, nothing points at it.
      if (!still || stop.signal.aborted) return;
      dropUpload(key, true);
      // Its field as it is now: a draft's edit moves to the draft's own id while the file goes up (`moveNote`).
      const { slot } = still;
      const h = attachedNow(slot);
      if (h.files.some((f) => f.id === kept.id)) return revoke(still.thumbUrl);
      const got: NoteFile = { id: kept.id, name: kept.name || name, media_type: kept.mime || mime, size, ...(still.thumbUrl ? { thumbUrl: still.thumbUrl } : {}) };
      putHeld(slot, { files: [...h.files, got], refs: h.refs });
    },
    (e: unknown) => {
      if (!upNow.some((x) => x.key === key)) return;
      if (stop.signal.aborted || (e instanceof Error && e.name === "UploadStopped")) return dropUpload(key);
      change(key, { state: "failed", why: e instanceof Error && e.message ? e.message : t("files.attach.notUploaded", { name }) });
    },
  );
}

/**
 * Starts uploading files picked, dropped or pasted on a field: as many as still fit under `NOTE_FILES_MOST` (counting
 * those uploaded and on their way). Says, in a few words, what was not taken; "" when all were.
 */
export function addNoteFiles(slot: string, files: readonly File[]): string {
  if (!files.length) return "";
  const have = attachedNow(slot).files.length + upNow.filter((u) => u.slot === slot).length;
  const room = Math.max(0, NOTE_FILES_MOST - have);
  let said = "";
  let take = files;
  if (files.length > room) {
    const over = files.length - room;
    said = room === 0 ? t("files.attach.full", { n: String(NOTE_FILES_MOST) }) : (over === 1 ? t("files.attach.overOne", { n: String(NOTE_FILES_MOST) }) : t("files.attach.overMany", { n: String(NOTE_FILES_MOST), over: String(over) }));
    take = files.slice(0, room);
  }
  const added: NoteUpload[] = take.map((file) => {
    const mime = file.type || "application/octet-stream";
    const thumbUrl = previewsItself(mime, file.size) && typeof URL !== "undefined" && typeof URL.createObjectURL === "function" ? URL.createObjectURL(file) : undefined;
    return { key: ++made, slot, file, name: file.name || "file", mime, size: file.size, loaded: 0, state: "up", why: "", ...(thumbUrl ? { thumbUrl } : {}), stop: new AbortController() };
  });
  putUps([...upNow, ...added]);
  for (const u of added) run(u.key);
  return said;
}

/** Stops a file on its way up (nothing more of it is sent) and takes it off; one that failed is taken off. */
export function cancelNoteUpload(key: number): void {
  const u = upNow.find((x) => x.key === key);
  if (!u) return;
  u.stop.abort();
  dropUpload(key);
}

/** Tries a failed upload again, from its own file. */
export function retryNoteUpload(key: number): void {
  if (!upNow.some((x) => x.key === key && x.state === "failed")) return;
  run(key);
}

/**
 * Puts what a field carries in place (a draft's own files and references as its edit opens, a waiting reply's as it is
 * edited again): what it held before goes, uploads and all.
 */
export function seedNote(slot: string, h: { files?: readonly NoteFile[]; refs?: readonly NoteRef[] }): void {
  clearNote(slot);
  putHeld(slot, { files: [...(h.files ?? [])], refs: [...(h.refs ?? [])] });
}

/**
 * Moves everything a field carries to another (a draft's edit, open as the hub names the draft: `edit:opt:dnt:…` to
 * `edit:dnt_…`): what `to` held goes; the files keep their previews, and one still going up, or failed, goes on under
 * `to`, never stopped.
 */
export function moveNote(from: string, to: string): void {
  if (from === to) return;
  clearNote(to);
  const h = heldNow.get(from);
  if (h) {
    putHeld(to, h);
    putHeld(from, null);
  }
  if (upNow.some((u) => u.slot === from)) putUps(upNow.map((u) => (u.slot === from ? { ...u, slot: to } : u)));
}

/** Lets go of everything a field carries: what is still going up stops, and its previews are let go of. */
export function clearNote(slot: string): void {
  for (const u of upNow.filter((x) => x.slot === slot)) {
    u.stop.abort();
    dropUpload(u.key);
  }
  const h = heldNow.get(slot);
  if (!h) return;
  putHeld(slot, null);
  for (const f of h.files) revoke(f.thumbUrl);
}

/** Takes off a field what went with its send (added while it was on its way, the rest stays). */
export function dropSent(slot: string, sent: NoteCarried): void {
  const h = attachedNow(slot);
  const files = h.files.filter((f) => !sent.files.includes(f.id));
  const refs = h.refs.filter((r) => !sent.refs.some((x) => x.kind === r.kind && x.id === r.id));
  if (files.length === h.files.length && refs.length === h.refs.length) return;
  putHeld(slot, { files, refs });
  for (const f of h.files) if (!files.includes(f)) revoke(f.thumbUrl);
}

// ----------------------------------------------------------------------------------- read off a note or a reply

/** A note's or a reply's files as a field holds them (a draft's edit, a waiting reply edited again). */
export function heldFiles(files: readonly string[] | undefined, stored: readonly NoteStoredFile[] | undefined): NoteFile[] {
  const byId = new Map((stored ?? []).map((s) => [s.id, s]));
  const ids = files?.length ? files : (stored ?? []).map((s) => s.id);
  const out: NoteFile[] = [];
  for (const id of ids) {
    if (!id || out.some((f) => f.id === id)) continue;
    const s = byId.get(id);
    out.push({ id, name: s?.name ?? "", media_type: s?.mime ?? "", size: s?.size ?? 0 });
  }
  return out;
}

/**
 * A note's or a reply's references as a field holds them, each by its kind on the wire: the hub resolves a task as
 * `task` and a discussion as `discussion`, which go back as `item` and `thread` (`openKind`).
 */
export function heldRefs(refs: readonly (NoteResolvedRef | NoteRef)[] | undefined): NoteRef[] {
  const out: NoteRef[] = [];
  for (const r of refs ?? []) {
    if (!r?.id) continue;
    const kind = openKind(r.kind) as NoteRefKind;
    if (!out.some((x) => x.kind === kind && x.id === r.id)) out.push({ kind, id: r.id, title: r.title ?? "" });
  }
  return out;
}

/** What a field's files are, as a note's `stored` reads them (for a reply that waits). */
export function storedOf(files: readonly NoteFile[]): NoteStoredFile[] {
  return files.map((f) => ({ id: f.id, name: f.name, mime: f.media_type, size: f.size }));
}
