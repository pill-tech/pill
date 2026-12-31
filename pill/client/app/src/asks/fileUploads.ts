// Files going up for a `file` part of an ask (Asks v2, slice 5b), kept outside any card or screen: an upload started on
// the ask's own screen goes on when the member steps to another ask (J, K, Back) and lands in what the part holds
// (`held.ts`), so it is never lost and never sent twice. Each goes through the app's own upload (`attach/transfer.ts`:
// whole or in pieces, at most three at once, relay-paced), can be stopped while it goes, and one that failed stays,
// with why, to be tried again or taken off. A part that takes one file keeps one: a new one stops the last and takes
// its place once it is up. When the part's hold is let go of (answered, its ask closed), what is still going stops.
// The comment beside an answer carries files too (`slot: "note"`): the same uploads, kept apart from a `file` part's
// (they land in `Held.noteFiles`, counted in `Held.noteUploading`), so neither ever takes the other's place.

import { createSignal } from "solid-js";
import { isSlowRelay, lineTakesBytes, mayCrossRelay, send } from "../sync";
import { directUpload, hubPipelinesUploads, relayFragment } from "../files/stream";
import { plainReason } from "../attach/format";
import { UploadStopped, inTurn, uploadFile } from "../attach/transfer";
import { isPictureType, mimeOf } from "../deliverables/adapters/routing";
import { heldNow, hold, holdFrom, onLetGo, revokeThumb } from "./held";
import type { HeldFile } from "./held";
import { FILE_PART_MOST } from "./fileWords";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

/** Where an upload lands: a `file` part's answer, or the comment beside a part's answer. */
export type Slot = "answer" | "note";

/** One file on its way up, or one that failed. */
export type Upload = {
  key: number;
  ask: string;
  part: string;
  slot: Slot;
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
};

/** A picture larger than this has no preview while it goes up: the page never holds a large one whole for a thumbnail. */
export const THUMB_MOST = 20 * 1024 * 1024;

/**
 * Whether a file going up shows itself as its preview: a picture of at most `THUMB_MOST`, never a CAD drawing (no browser
 * draws one) or an SVG (drawn from a `blob:` address, opened in a tab of its own, it would run its scripts as the app:
 * `md/imageRef.ts`).
 */
export function previewsItself(mime: string, size: number): boolean {
  return isPictureType(mime) && mimeOf(mime) !== "image/svg+xml" && size <= THUMB_MOST;
}

const [list, setList] = createSignal<readonly Upload[]>([], { ownedWrite: true });
let now: readonly Upload[] = [];
const put = (next: readonly Upload[]) => {
  now = next;
  setList(() => next);
};
let made = 0;

/** What each file uploaded in this page was called, by the id the hub gave it: an answer drawn before the hub kept its files reads them here. */
const known = new Map<string, Omit<HeldFile, "thumbUrl">>();
const KNOWN_MOST = 512;
export function knownFile(id: string): Omit<HeldFile, "thumbUrl"> | undefined {
  return known.get(id);
}

/** The uploads of one part's slot, going or failed, in the order they began. Read in a tracked scope, wakes it as they move. */
export function uploadsOf(ask: string, part: string, slot: Slot = "answer"): Upload[] {
  return list().filter((u) => u.ask === ask && u.part === part && u.slot === slot);
}

const ofSlot = (ask: string, part: string, slot: Slot) => (u: Upload) => u.ask === ask && u.part === part && u.slot === slot;

/**
 * Says on the part how many of a slot's files are still going (`Held.uploading`, `Held.noteUploading`): what holds its
 * answer back.
 */
function sayGoing(ask: string, part: string, slot: Slot): void {
  const n = now.filter((u) => ofSlot(ask, part, slot)(u) && u.state === "up").length;
  const h = heldNow(ask, part);
  if (slot === "note") {
    if ((h.noteUploading ?? 0) !== n) hold(ask, part, { noteUploading: n });
  } else if ((h.uploading ?? 0) !== n) hold(ask, part, { uploading: n });
}

const change = (key: number, patch: Partial<Upload>) => put(now.map((u) => (u.key === key ? { ...u, ...patch } : u)));

/** Takes an upload off the list, its preview let go of unless `keepThumb` (it went to what the part holds). */
function drop(key: number, keepThumb = false): void {
  const u = now.find((x) => x.key === key);
  if (!u) return;
  put(now.filter((x) => x.key !== key));
  if (!keepThumb) revokeThumb(u.thumbUrl);
}

/**
 * Told of each file the moment it lands, by the upload's `key` and the `id` the hub gave it, before the page redraws:
 * the control (`FileUpload.tsx`) still sees which going chip holds the focus, and moves it to the file that landed.
 */
const landWatchers = new Set<(ask: string, part: string, key: number, id: string, slot: Slot) => void>();
export function onUploadLanded(fn: (ask: string, part: string, key: number, id: string, slot: Slot) => void): () => void {
  landWatchers.add(fn);
  return () => landWatchers.delete(fn);
}

function run(key: number, several: boolean): void {
  const u = now.find((x) => x.key === key);
  if (!u) return;
  const stop = new AbortController();
  change(key, { stop, state: "up", why: "", loaded: 0 });
  sayGoing(u.ask, u.part, u.slot);
  const { ask, part, slot, file, name, mime, size } = u;
  void inTurn(() =>
    uploadFile((n, args) => send(n, args).answer as Promise<{ ok: boolean; output?: unknown; reason?: unknown }>, file, name, mime, {
      fail: (reason) => plainReason(reason, t("inbox.files.couldnt", { name })),
      stopped: () => stop.signal.aborted,
      relay: mayCrossRelay,
      binary: lineTakesBytes,
      direct: directUpload(),
      pipelined: hubPipelinesUploads,
      fragment: relayFragment,
      slow: isSlowRelay,
      onProgress: (sent) => {
        if (!stop.signal.aborted) change(key, { loaded: sent });
      },
    }),
  ).then(
    (kept) => {
      const still = now.find((x) => x.key === key);
      // Stopped, or taken off, after its last piece went: the hub keeps it, nothing holds it.
      if (!still || stop.signal.aborted) return;
      const got: HeldFile = { id: kept.id, name: kept.name || name, media_type: kept.mime || mime, size, ...(still.thumbUrl ? { thumbUrl: still.thumbUrl } : {}) };
      known.set(got.id, { id: got.id, name: got.name, media_type: got.media_type, size: got.size });
      if (known.size > KNOWN_MOST) known.delete(known.keys().next().value!);
      // Before the going chip is taken off: a watcher that fails never keeps the file from landing.
      for (const fn of landWatchers) {
        try {
          fn(ask, part, key, got.id, slot);
        } catch {
          /* the file lands all the same */
        }
      }
      drop(key, true);
      // Landed in what the part holds as last written, and not an edit: the member did nothing now, so an asker's
      // rewrite made while it went up is still said on the part, its answer still going with the revision read before.
      if (slot === "note") holdFrom(ask, part, (h) => ({ noteFiles: [...(h.noteFiles ?? []), got], why: "" }), false);
      else holdFrom(ask, part, (h) => ({ files: several ? [...(h.files ?? []), got] : [got], why: "" }), false);
      sayGoing(ask, part, slot);
    },
    (e: unknown) => {
      if (!now.some((x) => x.key === key)) return;
      if (e instanceof UploadStopped || stop.signal.aborted) {
        drop(key);
      } else {
        change(key, { state: "failed", why: e instanceof Error && e.message ? e.message : t("inbox.files.couldnt", { name }) });
      }
      sayGoing(ask, part, slot);
    },
  );
}

/**
 * Starts uploading files picked, dropped or pasted on a part. One file only (`several` false): the first is taken, and
 * whatever was going before is stopped. Several: as many as still fit under `FILE_PART_MOST`. Says, in a few words, what
 * was not taken; empty when all were. `slot`: the part's answer (a `file` part), or the comment beside it, which always
 * takes several.
 */
export function startUploads(ask: string, part: string, files: File[], several: boolean, slot: Slot = "answer"): string {
  if (slot === "note") several = true;
  if (!files.length) return "";
  let note = "";
  let take = files;
  if (!several) {
    if (files.length > 1) note = t("inbox.files.onlyOne");
    take = files.slice(0, 1);
    for (const u of now.filter(ofSlot(ask, part, slot))) {
      u.stop.abort();
      drop(u.key);
    }
  } else {
    const h = heldNow(ask, part);
    const have = ((slot === "note" ? h.noteFiles : h.files) ?? []).length + now.filter(ofSlot(ask, part, slot)).length;
    const room = Math.max(0, FILE_PART_MOST - have);
    if (files.length > room) {
      const over = files.length - room;
      note = room === 0 ? t("inbox.files.upTo", { n: FILE_PART_MOST }) : over === 1 ? t("inbox.files.over1", { n: FILE_PART_MOST }) : t("inbox.files.over", { n: FILE_PART_MOST, over });
      take = files.slice(0, room);
    }
  }
  const added: Upload[] = take.map((file) => {
    const mime = file.type || "application/octet-stream";
    const thumbUrl = previewsItself(mime, file.size) && typeof URL.createObjectURL === "function" ? URL.createObjectURL(file) : undefined;
    return { key: ++made, ask, part, slot, file, name: file.name || "file", mime, size: file.size, loaded: 0, state: "up", why: "", ...(thumbUrl ? { thumbUrl } : {}), stop: new AbortController() };
  });
  put([...now, ...added]);
  // The member's own edit: a "changed" said on the part was looked at.
  if (added.length) hold(ask, part, { changed: false });
  for (const u of added) run(u.key, several);
  return note;
}

/** Stops one file on its way up: nothing more of it is sent, and it is taken off. */
export function cancelUpload(key: number): void {
  const u = now.find((x) => x.key === key);
  if (!u) return;
  u.stop.abort();
  drop(key);
  sayGoing(u.ask, u.part, u.slot);
}

/** Tries a failed upload again, from its own file. */
export function retryUpload(key: number, several: boolean): void {
  const u = now.find((x) => x.key === key && x.state === "failed");
  if (!u) return;
  // Tried again by the member: an edit, as the first try was.
  hold(u.ask, u.part, { changed: false });
  run(key, several);
}

/** Takes a failed (or going) upload off. */
export const dismissUpload = cancelUpload;

/** Takes an uploaded file off a part's answer, or off the comment beside it (`slot: "note"`). */
export function removeFile(ask: string, part: string, id: string, slot: Slot = "answer"): void {
  const h = heldNow(ask, part);
  if (slot === "note") {
    if (!(h.noteFiles ?? []).some((f) => f.id === id)) return;
    holdFrom(ask, part, (was) => ({ noteFiles: (was.noteFiles ?? []).filter((f) => f.id !== id), why: "" }));
    return;
  }
  if (!(h.files ?? []).some((f) => f.id === id)) return;
  holdFrom(ask, part, (was) => ({ files: (was.files ?? []).filter((f) => f.id !== id), why: "" }));
}

/** Stops every file still going up for a part's comment (its × put the comment away): a `file` part's own go on. */
export function clearNoteUploads(ask: string, part: string): void {
  const going = now.filter(ofSlot(ask, part, "note"));
  if (!going.length) return;
  for (const u of going) {
    u.stop.abort();
    drop(u.key);
  }
  sayGoing(ask, part, "note");
}

// A part's hold let go of whole (answered, put away, its ask closed): whatever of it is still going stops.
onLetGo((ask, part) => {
  for (const u of now.filter((x) => x.ask === ask && x.part === part)) {
    u.stop.abort();
    drop(u.key);
  }
});
