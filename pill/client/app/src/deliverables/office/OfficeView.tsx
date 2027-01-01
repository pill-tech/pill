// The Office adapter: Pill Office, built in. Workbooks, documents and decks open and edit in the page with no server
// and no container: `crates/office` (as WebAssembly, `wasm.worker.ts`) reads the file, stages every edit as a typed
// operation and writes the result, verified, against the revision's own bytes; `@p10node/office-engine` only draws.
// Untouched parts (charts, macros, comments, masters, media…) are kept byte for byte.
//
// This view owns what the three editors share: opening the bytes, the edit session and its journal, Undo and Redo, the
// save every edit makes by itself (`AUTOSAVE_MS` after the last one; at once on Cmd/Ctrl+S, leaving the page, closing
// or "Send updates to thread"), a conflict or a failed save said in one line with its way out, the capability
// disclosure, and Compare's summary.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import { Portal } from "@solidjs/web";
import { Ic } from "../../ui";
import type { DeliverableAdapterProps } from "../adapterContract";
import { keptWords } from "../adapterContract";
import { closed, sentences } from "../around";
import { ChromeTools, IconTool, ToolGroup, ToolSep } from "../ChromeTools";
import { hasFeature } from "../../features";
import { confirmDiscard, useDeliverableHost } from "../hostContext";
import FallbackCard from "../FallbackCard";
import { localFileOf, localRangeOf, readHeldBounded } from "../localBytes";
import { aborted, isStop, readBody, throttled } from "../../files/progress";
import type { OnProgress, StreamProgress } from "../../files/progress";
import { isSafeFileUrl } from "../types";
import { CapabilityDisclosure } from "./CapabilityDisclosure";
import { changeLine, officeCompareChanges } from "./diffWords";
import DocumentEditor from "./DocumentEditor";
import { documentXml } from "./docModel";
import { HELD_WORDS, OfficeEditSession, restoreNotice, type SessionState, type SessionView } from "./editSession";
import type { OfficeEditorApi } from "./officeEditor";
import { deliverableExt } from "./officeFormats";
import { cellSpanOps, disclosureItems, lockedTargets, type CellWrite } from "./officeOps";
import { ooxmlKindOf, type OfficeChangeSet, type OfficePatch } from "./officeTypes";
import { OpJournal } from "./opJournal";
import { DROPPED, FileTile, Streaming, useReread } from "../adapters/shared";
import { CARD_MOST } from "../adapters/safety";
import { OfficeSaveFlow } from "./saveFlow";
import PresentationEditor from "./PresentationEditor";
import { REDLINE_WORDS, planRedline, refusalSaid, rewritesKept, stampOf, type RedlinePlan } from "./redlineModel";
import { failureWords, REFUSAL_WORDS, SESSION_WORDS, unopenedBy, unopenedWords, type UnopenedWhy } from "./refusalWords";
import SpreadsheetEditor from "./SpreadsheetEditor";
import { sharedOfficeWasm } from "./wasmClient";
import { saveFileData } from "../../files/download";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";
import "./css/office.css";

export const OFFICE_WORDS = {
  get opening() { return t("deliverables.pr.opening"); },
  get openFailed() { return t("deliverables.office.thisFileCouldNotBeOpened"); },
  get closeUnsaved() { return t("deliverables.save.closeUnsaved"); },
  get discard() { return t("deliverables.save.discardEdits"); },
  get keepCopy() { return t("deliverables.save.downloadMyVersion"); },
  get discardAsk() { return t("deliverables.save.dropYourUnsavedEdits"); },
  get tryAgain() { return t("deliverables.tryAgain"); },
  get discardHeld() { return t("deliverables.discard"); },
  get dismiss() { return t("deliverables.dismiss"); },
  get retry() { return t("deliverables.retry"); },
  get unsavedSend() { return t("deliverables.office.unsavedSend"); },
  get protected() { return t("deliverables.office.protected"); },
  get changes() { return t("deliverables.pr.whatChanged"); },
} as const;

/** A file larger than a card's glimpse reads (`CARD_MOST`): the card says what it is and how large. */
class OfficeUnread extends Error {
  constructor(readonly size: number) {
    super("Not read for a card");
  }
}

/** The read of a file's bytes broke off (the line dropped, the machine went away): worth Try again. */
class OfficeDropped extends Error {}

/** Whether a file's bytes can be read from its address: one a browser may fetch, or a range read held here. */
const readableUrl = (url: string): boolean => isSafeFileUrl(url) || !!localRangeOf(url);

/**
 * The bytes a file address holds, of any size: held on this device or read by range over the line, else read once; said
 * as they come in, and let go by `signal`. `most`: a card's.
 */
async function readBytes(url: string, signal: AbortSignal, onProgress?: OnProgress, most = Infinity): Promise<Uint8Array> {
  const local = localFileOf(url);
  if (local) return new Uint8Array(await local.arrayBuffer());
  const dropped = (e: unknown): never => {
    if (isStop(e) || signal.aborted) throw aborted();
    throw e instanceof OfficeUnread ? e : new OfficeDropped(OFFICE_WORDS.openFailed);
  };
  const ranged = localRangeOf(url) ? await readHeldBounded(url, most, signal, onProgress).catch(dropped) : null;
  if (ranged?.s === "big") throw new OfficeUnread(ranged.size);
  if (ranged) return ranged.bytes;
  const res = await fetch(new URL(url, location.href).href, { credentials: "same-origin", signal }).catch(dropped);
  if (!res.ok) throw new Error(OFFICE_WORDS.openFailed);
  const said = Number(res.headers.get("content-length") ?? 0);
  if (said > most) {
    await res.body?.cancel().catch(() => undefined);
    throw new OfficeUnread(said);
  }
  const blob = await readBody(res, { onProgress, signal, most, over: () => new OfficeUnread(said) }).catch(dropped);
  return new Uint8Array(await blob.arrayBuffer());
}

export default function OfficeView(props: DeliverableAdapterProps) {
  const host = useDeliverableHost();
  const wasm = sharedOfficeWasm();
  const compact = () => props.placement === "inline";
  const [phase, setPhase] = createSignal<"opening" | "ready" | "large" | "unreadable" | "error" | "dropped" | "unread">("opening", { ownedWrite: true });
  /** How far the read of its bytes has got; null before the first, and once they are all in (the engine opens them). */
  const [progress, setProgress] = createSignal<StreamProgress | null>(null, { ownedWrite: true });
  /** Its bytes not read (`phase` `unread`): cancelled by the person (`load`), or more than a card reads. */
  const [unread, setUnread] = createSignal<{ size: number | null; load: boolean }>({ size: null, load: false }, { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });
  const [state, setState] = createSignal<SessionState | null>(null, { ownedWrite: true });
  const [inFlight, setInFlight] = createSignal(0, { ownedWrite: true });
  const [conflict, setConflict] = createSignal(false, { ownedWrite: true });
  /** The last save failed (not a conflict): Retry is offered, and nothing saves by itself until the next edit. */
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [notice, setNotice] = createSignal<string | null>(null, { ownedWrite: true });
  const [diff, setDiff] = createSignal<OfficeChangeSet | null>(null, { ownedWrite: true });
  let disposed = false;
  /**
   * The session, held plainly (its changes are signalled through `state`): Solid 2 flushes signal writes later, and a
   * read right after opening (whether editing is on, the word the bar says) must already see it.
   */
  let live: OfficeEditSession | null = null;
  /**
   * A save the hub refused as a conflict, held plainly as well (as `live` is): a Cmd/Ctrl+S, a close or a send right
   * after it must already see it, so the refused save is never sent again (#21955 residual 2).
   */
  let inConflict = false;
  const markConflict = (on: boolean) => {
    inConflict = on;
    setConflict(on);
  };
  /** Held plainly as well, for the same reason: the next edit reads it right after a save failed. */
  let saveFailed = false;
  /** The words the last failed save said (its notice), cleared once nothing they spoke of is unsaved. */
  let failMessage: string | null = null;
  const markFailed = (on: boolean) => {
    saveFailed = on;
    setFailed(on);
  };
  /** A save landed, or an Undo came back to what is saved: the notice no longer says the edits couldn't be saved. */
  const dropFailMessage = () => {
    if (failMessage !== null && untrack(notice)?.includes(failMessage)) setNotice(null);
    failMessage = null;
  };
  /**
   * The revision the next save expects as the head (and its bytes' sha256): the one opened, then each one a save here
   * made. Held here, never read from `props.revision` alone: the surface hands the mount its own save's revision in
   * place a beat after the save lands, and a save in between must not expect the one before it.
   */
  let expectHead: string | null = untrack(() => props.revision?.id ?? null);
  let expectSha256: string | null = untrack(() => props.revision?.sha256 ?? null);
  /** The sha256 of the bytes the last save here stored: a revision that holds them is this mount's own. */
  let savedSha256: string | null = null;

  const report = (s: Parameters<DeliverableAdapterProps["onSaveStateChange"]>[0], detail?: Parameters<DeliverableAdapterProps["onSaveStateChange"]>[1]) => {
    if (!disposed) props.onSaveStateChange(s, detail);
  };

  const inspection = () => {
    state();
    return live?.view.inspection ?? null;
  };
  /**
   * Journaled edits the engine failed to apply on opening (a crash, not a refusal): kept, with Try again and Discard.
   * Nothing else is edited meanwhile, so the journal holding them is never overwritten.
   */
  const held = () => {
    state();
    return live?.isHeld ?? false;
  };
  const protectedFile = () => {
    const a = inspection()?.audit;
    return !!a && (a.is_encrypted === true || a.has_digital_signatures === true);
  };
  /** The file itself may be edited here (the person's rights and the place aside). */
  const writable = () => {
    const i = inspection();
    return !!i && i.kind === ooxmlKindOf(deliverableExt(props.deliverable), props.deliverable.media_type) && i.capabilities.level === "editable" && !protectedFile();
  };
  /**
   * The file may be edited here at all; `canEdit` adds what passes (a conflict, held edits). A save landing in the
   * background never stops editing: edits made meanwhile are saved by the next one.
   */
  const mayEdit = () => writable() && !props.readOnly && !!host?.saveSink && !compact() && props.placement !== "compare";
  const canEdit = () => mayEdit() && !conflict() && !held();
  const dirty = () => state()?.dirty ?? false;

  /**
   * Said in the notice line. While a failed save stands its words stay after it (an edit refused): Retry there is the
   * save's. Many notices end in no stop (`Clear filters to sort`), so each is closed before the failure's words follow.
   */
  const say = (text: string) => setNotice(saveFailed && failMessage && text !== failMessage ? sentences(closed(text), failMessage) : text);

  /** A Word file's tracked changes and comments are reviewed here: the hub offers it, and the file is one. */
  const redline = createMemo(() => hasFeature("docx_track_changes_ui") && inspection()?.kind === "docx");
  /** Who writes a tracked edit or a comment here, and now. */
  const stamp = () => stampOf(host?.memberName?.());

  /**
   * The state the bar is told for what is staged now (it says no word for edits waiting or a save landing). While a
   * save uploads it stays "saving": the revision it makes is this mount's own, taken in place once it lands.
   */
  /** An editor's open box holds words not yet staged (`OfficeEditorApi.draft`): leaving the page asks first meanwhile. */
  let draftOpen = false;
  const reportStaged = (s: SessionState) => {
    const open = draftOpen ? { openDraft: true } : {};
    if (flow.saving) {
      if (s.dirty) report("saving", { pendingEdits: s.ops, ...open });
    } else if (s.dirty) report("unsaved", { pendingEdits: s.ops, ...open, ...(saveFailed ? { failed: true, message: failMessage ?? SESSION_WORDS.saveFailed } : {}) });
    else if (draftOpen) report("unsaved", { pendingEdits: 0, openDraft: true });
    else report(untrack(canEdit) || untrack(writable) ? "saved" : "readonly", { reset: true });
  };
  /** Each editor's way to stage its open box now, the box left open (`OfficeEditorApi.onStageOpen`). */
  const stagers = new Set<() => Promise<unknown>>();
  const onStageOpen = (fn: () => Promise<unknown>) => {
    stagers.add(fn);
    return () => void stagers.delete(fn);
  };
  const draft = (open: boolean) => {
    if (open === draftOpen) return;
    draftOpen = open;
    if (live) reportStaged(live.state);
  };
  /** A change of the session: said, and saved by itself a beat after the last one (`saveFlow.ts`). */
  const changed = (s: SessionState) => {
    // A change that stands after a failed save tries again (by itself, a beat after it). Cleared here and nowhere sooner:
    // an edit, Undo or Redo refused, or with no step to take, changes nothing, so the failure and its Retry stay; and
    // before `schedule`, which saves nothing by itself while a failure stands.
    if (saveFailed) markFailed(false);
    reportStaged(s);
    if (s.dirty) flow.schedule();
    else {
      flow.cancel();
      dropFailMessage();
    }
  };

  // ------------------------------------------------------------------------------------------------ opening

  /** Reads the file on after its read broke off, from the address given (a fresh one) or the one it had. */
  let readOn: ((fresh: string | null) => void) | null = null;
  const reread = useReread(() => phase() === "dropped", () => props.fileUrl, (fresh) => readOn?.(fresh), { follows: false });
  /** Cancel: the read under way let go; Load file reads it anew (`readOn`). */
  let cancelRead: (() => void) | null = null;
  /**
   * The file's bytes; a read that broke off says so and waits for Try again, or a new line, and one the person cancelled
   * waits for Load file. Gone with the view (`signal`).
   */
  const readUntilIn = async (url: string, signal: AbortSignal): Promise<Uint8Array> => {
    for (let at = url; ; ) {
      const mine = new AbortController();
      const gone = () => mine.abort();
      signal.addEventListener("abort", gone, { once: true });
      cancelRead = gone;
      const said = throttled((p) => !mine.signal.aborted && void setProgress(p));
      try {
        return await readBytes(at, mine.signal, said, compact() ? CARD_MOST : Infinity);
      } catch (e) {
        const cancelled = mine.signal.aborted && !signal.aborted;
        if ((!(e instanceof OfficeDropped) && !cancelled) || signal.aborted) throw e;
        if (cancelled) setUnread({ size: untrack(progress)?.total ?? null, load: true });
        setPhase(cancelled ? "unread" : "dropped");
        const fresh = await new Promise<string | null>((next) => (readOn = next));
        readOn = null;
        if (fresh && readableUrl(fresh)) at = fresh;
        setPhase("opening");
      } finally {
        said.stop();
        signal.removeEventListener("abort", gone);
        cancelRead = null;
        setProgress(null);
      }
    }
  };
  onSettled(() => {
    const url = untrack(() => props.fileUrl);
    if (!readableUrl(url)) {
      setError(t("deliverables.office.thisFilesAddressCantBeOpened"));
      setPhase("error");
      return;
    }
    const rev = untrack(() => props.revision);
    const deliverableId = untrack(() => props.deliverable.id);
    const journal = new OpJournal({ deliverableId, baseRevisionId: rev?.id ?? null, baseSha256: rev?.sha256 ?? null });
    // Each save moves the journal to the revision it made: edits after it are kept on the bytes it stored.
    const journalFor = (version: string, sha256: string) => new OpJournal({ deliverableId, baseRevisionId: version, baseSha256: sha256 });
    let unsubscribe: (() => void) | null = null;
    const reading = new AbortController();
    // A crashed engine needs nothing here: it keeps nothing between calls, the view's bytes and the steps live on this
    // side, and the next call starts a fresh worker (a crash while staging is tried once more there).
    (async () => {
      const bytes = await readUntilIn(url, reading.signal);
      if (disposed) return;
      // A read-only view (an old revision, Compare's other side, a card) never restores staged edits.
      const editable = !untrack(() => props.readOnly) && untrack(() => props.placement) !== "inline" && untrack(() => props.placement) !== "compare";
      const { session: s, restored, dropped } = editable
        ? await OfficeEditSession.open(bytes, wasm, journal, journalFor)
        : await OfficeEditSession.open(bytes, wasm, new OpJournal({ deliverableId: "", baseRevisionId: null, baseSha256: null }, null));
      if (disposed) return;
      live = s;
      setState(s.state);
      unsubscribe = s.subscribe((next) => {
        setState(next);
        changed(next);
      });
      setPhase("ready");
      if (restored > 0) {
        say(SESSION_WORDS.restored);
        // Edits kept from before a reload save themselves, as any edit does.
        changed(s.state);
      } else {
        // Journaled edits the engine refused on opening no longer fit this version: they are dropped, and said so, as
        // Try again on held edits says it (#21955 residual 3), never lost without a word.
        if (dropped > 0) say(HELD_WORDS.dropped);
        // A file that never opens is not one to read: the bar says no Read-only beside why.
        if (!s.isHeld && untrack(kind) && !untrack(canEdit)) report("readonly");
      }
    })().catch((e: unknown) => {
      if (disposed) return;
      if (e instanceof OfficeUnread) {
        setUnread({ size: e.size, load: false });
        setPhase("unread");
        return;
      }
      const why = unopenedBy(e);
      if (why) {
        setPhase(why);
        return;
      }
      setError(failureWords(e, "open"));
      setPhase("error");
    });
    return () => {
      disposed = true;
      flow.stop();
      unsubscribe?.();
      reading.abort();
    };
  });

  // The bar's word follows the file turning editable, or read-only, in place: a proposal accepted (the same revision, now
  // the head, kept mounted) said `Read-only` as it opened, no longer says so after Accept. Only once open, and only
  // while nothing is staged, saving, held, in a conflict or after a failed save: those say their own word (Save failed
  // keeps its Retry). The save under way is the save flow's (`flow.saving`), read only once the file is open.
  createEffect(
    () => (phase() === "ready" ? mayEdit() : null),
    (may, was) => {
      const s = live;
      if (may === null || was === null || was === undefined || may === was || !s) return;
      if (s.dirty || s.isHeld || inConflict || saveFailed || flow.saving) return;
      report(may ? "saved" : "readonly", { reset: true });
    },
  );

  // ------------------------------------------------------------------------------------------------ editing

  /**
   * What Undo goes by after words are refused (`history`): the order things were asked in, never the one they were
   * answered in. `asks` numbers them, only ever up; `heard` counts the answers, `empty` the numbered edits that came to
   * be staged with nothing to write (a Replace whose match has gone): neither landed nor refused.
   */
  let asks = 0;
  let heard = 0;
  let empty = 0;
  /** The edit last landed, so the one an Undo would undo: `asked`, when its words were finished; `turn`, when it came to be staged. */
  let landed = { asked: 0, turn: 0 };
  /** The newest thing refused: words by when they were finished (`asked`), anything else by its turn. */
  const lost = { asked: 0, turn: 0 };
  const asked = () => ++asks;
  const refused = (at?: number) => {
    heard += 1;
    if (at === undefined) lost.turn = ++asks;
    else lost.asked = Math.max(lost.asked, at);
  };
  /** What was refused was asked after the edit last landed: that edit is an earlier one, not what Undo was pressed for. */
  const refusedSince = () => landed.asked < lost.asked || landed.turn < lost.turn;
  const stage = async (label: string, ops: OfficePatch[], at?: number, cell?: CellWrite | null): Promise<boolean> => {
    // An insert that finishes after the view closed (a photo still being read) never lands in the closed session: its
    // journal would bring the picture back on the next open. One asked while the close guard settles (an insert resuming
    // from its wait on an Undo) is the guard's: `flow.settle` waits until the session is quiet, so it is saved with it.
    if (disposed) return false;
    const s = live;
    if (!s || !untrack(canEdit)) return false;
    if (ops.length === 0) {
      if (at !== undefined) empty += 1;
      return false;
    }
    setInFlight((n) => n + 1);
    const turn = ++asks;
    try {
      // Every edit of a Word file goes by here, so none goes round Track (`redlineModel.ts` `planRedline`).
      const who = untrack(redline) ? stamp() : null;
      const whole = ops[0]?.op === "docx_set_table_cell_text";
      const planned = (list: OfficePatch[], write?: CellWrite | null, apart?: boolean) => who && planRedline(list, s.view.inspection.document, who, write, apart);
      const plan = planned(ops, cell);
      // Words of the member's own withdrawn and typed again: looked at before they stand, so nothing else goes with them.
      const kept = (p: RedlinePlan) => async (was: SessionView, now: SessionView) => {
        const [a, b] = await Promise.all([documentXml(was.bytes), documentXml(now.bytes)]);
        return rewritesKept(p, { doc: was.inspection.document, xml: a }, { doc: now.inspection.document, xml: b }, who!.author) ? null : REDLINE_WORDS.holdsMore;
      };
      const once = (list: OfficePatch[], p: RedlinePlan | null) => s.stage({ label, ops: list }, p && (p.rewrites.length || p.withdrawn.length) ? kept(p) : undefined);
      const put = async (list: OfficePatch[], p: RedlinePlan | null, of = ops, write = cell) => {
        const done = await once(list, p);
        // Words of their own, typed again only to keep the new ones out of a comment, that may not be: left as they are.
        const parted = !done.ok && p?.mayPart && done.message === REDLINE_WORDS.holdsMore ? planned(of, write, true) : null;
        const again = parted && (await once(parted.ops, parted));
        return again?.ok ? again : done;
      };
      let r = await put(plan?.ops ?? ops, plan);
      // A cell with a symbol that is not to be written whole: in place, round the symbol. Refused too, the first is said.
      if (!r.ok && whole && cell) {
        const spans = cellSpanOps(cell);
        const again = planned(spans, cell);
        const placed = await put(again?.ops ?? spans, again, spans);
        if (placed.ok) r = placed;
      }
      // A paragraph of their own that holds more than its words: struck, as anyone's is.
      if (!r.ok && plan?.withdrawn.length && !plan.rewrites.length && r.message === REDLINE_WORDS.holdsMore) r = await s.stage({ label, ops: plan.struck });
      heard += 1;
      if (r.ok) landed = { asked: at ?? turn, turn };
      else if (at === undefined) lost.turn = Math.max(lost.turn, turn);
      else lost.asked = Math.max(lost.asked, at);
      if (!r.ok) say(plan ? refusalSaid(r.message, { settling: ops.some((o) => o.op === "docx_accept_revisions" || o.op === "docx_reject_revisions"), blocked: plan.blocked }) : r.message);
      else if (untrack(notice) === SESSION_WORDS.restored) setNotice(null);
      if (r.ok && !s.state.kept) say(SESSION_WORDS.notKept);
      return r.ok;
    } finally {
      setInFlight((n) => n - 1);
    }
  };

  /** An open box's own saves undone as its words are dropped (`OfficeEditorApi.takeBack`). */
  const takeBack = async (steps: readonly (readonly OfficePatch[])[]): Promise<boolean> => {
    const s = live;
    if (disposed || !s || !steps.length || !untrack(canEdit)) return false;
    if (saveFailed) markFailed(false);
    setInFlight((n) => n + 1);
    try {
      const ok = await s.takeBack(steps);
      // An Undo that waited for it finds nothing new written: it undoes the edit before the box.
      if (ok) empty += 1;
      return ok;
    } finally {
      setInFlight((n) => n - 1);
    }
  };

  /** One step back or forward, now. */
  const step = async (s: OfficeEditSession, redo: boolean) => {
    if (disposed || live !== s || !untrack(canEdit)) return;
    // An Undo or Redo in flight is an edit in flight: `busy()` holds every editor's edits back until it has run.
    setInFlight((n) => n + 1);
    try {
      const r = await (redo ? s.redo() : s.undo());
      if (!r.ok) say(r.message);
    } finally {
      setInFlight((n) => n - 1);
    }
  };
  /**
   * Undo and Redo. Words typed and not staged yet (an open box, or one a finger's press on Undo has just closed) are
   * staged first: they are the last thing done, so they are what Undo undoes. Run at once instead, it undid the edit
   * before them, and the words landing after it left nothing to redo. Settled before `inFlight` goes up, as a picture's
   * edit waits for what is in flight and is refused by it. With no words waiting it runs at once, as it always has;
   * pressed again while one waits, it takes its turn. Words refused (nothing staged for them) end it there: the edit
   * before them was never what was asked to be undone, nor is one still on its way as they were typed, landing meanwhile,
   * before or after they are refused. An edit asked after them (a tool pressed while their list rule was still asked) is
   * the last thing done, and is what it undoes. Where all it waited for was an edit with nothing to write (`empty`), it
   * undoes the last one as if nothing had been on its way.
   */
  let settling: Promise<void> | null = null;
  const history = (redo: boolean): Promise<void> => {
    const s = live;
    if (!s || !untrack(canEdit)) return Promise.resolve();
    const before = settling;
    if (!before && !draftOpen) return step(s, redo);
    const run: Promise<void> = (async () => {
      await before;
      // Read once the one before has run: words it staged or let go are no draft of this one's.
      const hadDraft = draftOpen;
      const beforeHeard = heard;
      const beforeEmpty = empty;
      await flow.settle(s);
      if (hadDraft && (heard === beforeHeard ? empty === beforeEmpty : refusedSince())) return;
      await step(s, redo);
    })()
      .catch(() => undefined)
      .finally(() => {
        if (settling === run) settling = null;
      });
    settling = run;
    return run;
  };

  /** Open drafts, the save by itself, one save at a time and the close guard (`saveFlow.ts`). */
  const flow = new OfficeSaveFlow({
    session: () => live,
    saveNow: (s) => saveNow(s),
    confirmDrop: () => confirmDiscard(host, OFFICE_WORDS.closeUnsaved),
    mayAutoSave: () => !disposed && !inConflict && !saveFailed && !!live && !live.isHeld && untrack(mayEdit),
  });
  const onFlush = (fn: () => Promise<unknown> | unknown) => flow.onFlush(fn);
  /** Saves now, open drafts first (Cmd/Ctrl+S, Retry, leaving the page): every edit, however many saves it takes. */
  const flushNow = () => {
    if (saveFailed) markFailed(false);
    return flow.flush();
  };

  async function saveNow(s: OfficeEditSession): Promise<boolean | "more"> {
    const sink = host?.saveSink;
    // In a conflict the hub has refused these edits against this revision: nothing sends them again (by itself,
    // Cmd/Ctrl+S, closing or "Send updates to thread"); only the notice's own actions (download or discard) move on.
    if (inConflict) return false;
    if (!sink || !s.dirty) return !s.dirty;
    report("saving", { pendingEdits: s.state.ops });
    const r = await s.save(sink, {
      name: untrack(() => props.deliverable.name),
      mediaType: untrack(() => props.deliverable.media_type),
      expectHead,
      expectSha256,
    });
    if (r.ok) {
      // The next save stands on this one: its revision (its bytes' sha256 when the hub said no revision).
      if (r.version) expectHead = r.version;
      expectSha256 = r.sha256 ?? null;
      savedSha256 = r.sha256 ?? null;
      dropFailMessage();
      markFailed(false);
      // The revision it made is this mount's own (the surface takes it in place); edits made while it uploaded wait
      // for the follow-up save.
      const own = { version: r.version, sha256: r.sha256 ?? null };
      if (s.dirty) {
        report("unsaved", { ...own, pendingEdits: s.state.ops });
        return "more";
      }
      report("saved", own);
      return true;
    }
    if (r.conflict) {
      markConflict(true);
      report("conflict", { message: r.message, pendingEdits: s.state.ops });
    } else {
      // Nothing saves by itself again until the next edit, Retry or Cmd/Ctrl+S.
      markFailed(true);
      failMessage = keptWords(r.message);
      report("unsaved", { message: r.message, failed: true, pendingEdits: s.state.ops });
      say(failMessage);
      return false;
    }
    say(r.message);
    return false;
  }

  // The surface hands this mount its own save's revision in place (a new revision and address, no remount): the file
  // is not read again and nothing here starts over. A revision holding exactly the bytes saved here, when the hub said
  // no revision for it, becomes the head the next save expects.
  createEffect(
    () => props.revision,
    (rev) => {
      if (!rev || rev.id === expectHead) return;
      if (savedSha256 && rev.sha256 === savedSha256) {
        expectHead = rev.id;
        expectSha256 = rev.sha256;
      }
    },
    { defer: true },
  );

  /** After a conflict: the edited file as it stands here, downloaded, so nothing typed is lost (#18966 M4). */
  const downloadMine = () => {
    const s = live;
    if (!s) return;
    void saveFileData({ data: new Blob([s.view.bytes as Uint8Array<ArrayBuffer>], { type: props.deliverable.media_type }), name: props.deliverable.name, mime: props.deliverable.media_type });
  };

  const discard = async () => {
    const s = live;
    if (!s) return;
    if (s.dirty && !(await confirmDiscard(host, OFFICE_WORDS.discardAsk))) return;
    flow.cancel();
    await s.discard();
    markConflict(false);
    markFailed(false);
    setNotice(null);
    report(props.readOnly ? "readonly" : "saved", { reset: true });
  };

  /** Retry, after a save failed: everything staged saved now, open drafts first. */
  const retry = () => {
    setNotice(null);
    void flushNow();
  };

  /**
   * Held edits, tried again; once at a time however often the button is pressed. A crash that keeps them held adds no
   * notice under the held line; a pause or dropped edits are said (`restoreNotice`).
   */
  let retrying = false;
  const retryHeld = async () => {
    const s = live;
    if (!s || retrying) return;
    retrying = true;
    try {
      const r = await s.restore();
      if (!r.ok) {
        const words = restoreNotice(r, s.isHeld);
        if (words) say(words);
      } else if (s.dirty) {
        say(SESSION_WORDS.restored);
        report("unsaved", { pendingEdits: s.state.ops });
      }
    } finally {
      retrying = false;
    }
  };

  /** Held edits that will not apply, dropped on purpose. */
  const discardHeld = async () => {
    const s = live;
    if (!s || retrying || !s.isHeld) return;
    if (!(await confirmDiscard(host, OFFICE_WORDS.discardAsk))) return;
    // Its emit reports the bar's word (nothing staged).
    await s.discard();
    setNotice(null);
  };

  // Cmd/Ctrl+S saves the main editor's edits now (a failed save tried again); with nothing to save it does nothing.
  // Never the read-only side or a card. In a conflict it is still kept from the browser (no page download) but sends
  // nothing: the refused save is never sent again (#21955 residual 2).
  const onKey = (e: KeyboardEvent) => {
    if (!(e.metaKey || e.ctrlKey) || e.altKey || e.key.toLowerCase() !== "s") return;
    if (compact() || props.placement === "compare" || !live) return;
    e.preventDefault();
    if (inConflict) return;
    void flushNow();
  };
  // Leaving the page (another tab, the app sent to the background, closed): what is staged is saved at once, as far
  // as it gets, an open cell or paragraph draft committed first even when nothing else was staged yet (the flush
  // commits drafts, then saves only what is dirty). A failed save or a conflict is left as it stands (Retry is the
  // person's).
  /** Something to save when the page goes: staged edits, or an open box holding words not yet staged. */
  const hasWork = () => !!live && !inConflict && !saveFailed && untrack(mayEdit) && (live.dirty || draftOpen);
  // The page left (closed, reloaded, navigated away): open boxes are committed and closed, then everything is saved.
  const onPageHide = () => {
    if (hasWork()) void flow.flush();
  };
  // The page hidden (another tab, another app, an iPad's app switcher): what an open box holds is staged without closing
  // it (Step 4b P2-B), then saved, so coming back finds the box still open where it was.
  const onHide = async () => {
    if (typeof document !== "undefined" && document.visibilityState !== "hidden") return;
    if (!hasWork()) return;
    await Promise.all([...stagers].map((f) => f().catch(() => undefined)));
    if (live?.dirty) void flow.save({ drafts: false }).catch(() => false);
  };
  if (typeof window !== "undefined") {
    window.addEventListener("keydown", onKey);
    window.addEventListener("pagehide", onPageHide);
    document.addEventListener("visibilitychange", onHide);
    onCleanup(() => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pagehide", onPageHide);
      document.removeEventListener("visibilitychange", onHide);
    });
  }

  // Before the surface closes: staged edits are saved first, settled again after each save; a save that fails, or edits
  // still coming after GUARD_MOST_SAVES saves, asks whether to drop them.
  const guard = () => flow.guard();
  const unguard = host?.guardClose?.(guard);
  onCleanup(() => unguard?.());
  // "Send updates to thread" (`#19158` P1-1): open drafts are staged and every staged edit saved before the member's
  // edits are read and sent; a save that fails says why in this file's own words, and nothing is sent.
  const unflush = host?.flushEdits?.(async () => {
    if (!live) return null;
    if (inConflict) return SESSION_WORDS.conflict;
    if (await flushNow().catch(() => false)) return null;
    return inConflict ? SESSION_WORDS.conflict : (untrack(notice) ?? OFFICE_WORDS.unsavedSend);
  });
  onCleanup(() => unflush?.());

  // ------------------------------------------------------------------------------------------------ Compare

  // Keyed on memos (words and the drawn bytes): a record read again with the same other side and the same view
  // (every `REREAD_MS`) never clears the diff and diffs the pair again (`#38144`, `engineering/solid-2-ui-hazards` §1).
  const compareUrl = createMemo(() => props.compareWith?.fileUrl ?? null);
  const viewBytes = createMemo(() => state()?.view.bytes ?? null);
  const inCompare = createMemo(() => props.placement === "compare");
  createEffect(
    () => [compareUrl(), viewBytes(), inCompare()] as const,
    ([other, view, comparing]) => {
      // A new pair is never summed up by the last one's diff, beside a stepper that started again.
      setDiff(null);
      if (!other || !view || !comparing || !readableUrl(other)) return;
      let stale = false;
      const reading = new AbortController();
      void readBytes(other, reading.signal)
        .then((before) => wasm.diffDocuments(before, view))
        .then((d) => !stale && !disposed && setDiff(d))
        .catch(() => !stale && setDiff(null));
      return () => {
        stale = true;
        reading.abort();
      };
    },
  );
  // The surface's stepper walks the same changes the summary lists: never "No differences" above "What changed".
  // Its callback returns nothing: an effect's return is its cleanup (Solid 2), and a setter's value is no function.
  createEffect(diff, (d) => void props.onCompareChanges?.(d ? officeCompareChanges(d) : null));
  onCleanup(() => props.onCompareChanges?.(null));

  // ------------------------------------------------------------------------------------------------ drawing

  const api: OfficeEditorApi = {
    get session() {
      return live!;
    },
    // Tracked through the state signal, read from the session itself: right after a stage resolves it is already the
    // new view, even before the signal's write is flushed.
    view: () => {
      state();
      return live!.view;
    },
    canEdit,
    mayEdit,
    // Only edits being applied hold the next one back: a save landing in the background never does.
    busy: () => inFlight() > 0,
    stage,
    takeBack,
    history,
    asked,
    refused,
    onFlush,
    draft,
    onStageOpen,
    locked: createMemo(() => lockedTargets(inspection()?.capabilities)),
    say,
    redline,
    stamp,
  };
  const items = createMemo(() => disclosureItems(inspection()?.capabilities, redline()));
  const readOnlyWhy = () => (protectedFile() ? OFFICE_WORDS.protected : inspection() && inspection()!.capabilities.level !== "editable" ? (inspection()!.capabilities.reason ?? REFUSAL_WORDS.unsupported) : null);
  const needsPassword = () => inspection()?.audit.is_encrypted === true;
  /** The editor that draws the file; null for one that never opens (even where the engine still told its kind, #56074). */
  const kind = () => {
    const k = inspection()?.kind;
    return !needsPassword() && (k === "xlsx" || k === "docx" || k === "pptx") ? k : null;
  };
  /** Why the file never opens, once that is known: the card in the editor's place says it, and no tools stand over it. */
  const unopened = (): UnopenedWhy | null => {
    const p = phase();
    if (p === "large" || p === "unreadable") return p;
    if (p !== "ready" || kind()) return null;
    return needsPassword() ? "password" : inspection()?.kind === "unknown" ? "foreign" : "unreadable";
  };
  const unopenedSaid = (why: UnopenedWhy) => {
    const ext = deliverableExt(props.deliverable);
    // Nothing is wrong with a file past the engine's own limits: its own glyph, never the fault's.
    const icon = why === "password" ? "i-lock" : why === "large" ? "i-doc" : "i-fault";
    return { icon, ...unopenedWords(why, ooxmlKindOf(ext, props.deliverable.media_type) ?? "xlsx", ext, host?.offersUpload?.() ?? false) };
  };
  /**
   * A document and a workbook draw their own single strip of tools (`strip`): Undo and Redo lead it and the disclosure
   * ends it, so no second row of the surface's stacks over the editor's (Iter 1.5). A deck keeps the surface's tools.
   * There is no Save: every edit saves itself.
   */
  const owns = () => kind() === "docx" || kind() === "xlsx";
  const phone = () => props.placement === "mobile";
  /** In a conflict the notice's own actions are the only ones left: no disabled Undo or Redo beside them. */
  const showHistory = () => (canEdit() || dirty()) && !conflict();
  /**
   * Pressed while words are being typed, Undo and Redo leave their box the focus until they run, as a strip's tools do.
   * Taken at the press (a phone's bar), the box closed and its words began to be staged before the click, which then
   * found the button busy: the tap did nothing.
   */
  const keepsFocus = (el: HTMLButtonElement) =>
    el.addEventListener("mousedown", (e) => {
      if (draftOpen) e.preventDefault();
    });
  const undoTool = () => <IconTool icon="i-undo" label={t("deliverables.undo")} ref={keepsFocus} disabled={!canEdit() || (state()?.staged ?? 0) === 0 || api.busy()} onClick={() => void history(false)} />;
  const redoTool = () => <IconTool icon="i-redo" label={t("deliverables.redo")} ref={keepsFocus} disabled={!canEdit() || (state()?.redo ?? 0) === 0 || api.busy()} onClick={() => void history(true)} />;
  /** What leads and ends an editor's own strip (`OfficeEditorProps.strip`). A phone's Undo and Redo are in its bar. */
  const strip = {
    /** The trail says View only itself (with why): the editor draws no View only token of its own beside it. */
    viewOnlyWhy: () => props.placement !== "compare" && !mayEdit() && !!readOnlyWhy(),
    lead: () => (
      // A phone's Undo and Redo stand in its top bar: its strip leads with nothing of the history.
      <Show when={showHistory() && !phone()}>
        <ToolGroup label={t("deliverables.edit.history")} class="dlv-strip-history">
          {undoTool()}
          {redoTool()}
        </ToolGroup>
        <ToolSep />
      </Show>
    ),
    trail: () => (
      // Read only, a list of what is kept says nothing (nothing is edited here): the disclosure is drawn only to say why
      // the whole file is view only (protected), standing for the editor's View only token then.
      <Show when={props.placement !== "compare" && (mayEdit() ? items().length > 0 : !!readOnlyWhy())}>
        <ToolSep />
        <CapabilityDisclosure items={items()} readOnlyWhy={readOnlyWhy()} />
      </Show>
    ),
  };

  return (
    <div class="dlv-office" data-kind={kind() ?? undefined} data-mode={canEdit() ? "edit" : "view"} data-placement={props.placement}>
      <Show when={!compact() && phase() === "ready" && kind() === "pptx"}>
        <ChromeTools label={t("deliverables.edit")}>
          {/* In a conflict the notice's own actions are the only ones left: no disabled Undo or Redo beside them. */}
          <Show when={showHistory()}>
            <ToolGroup label={t("deliverables.edit.history")}>
              {undoTool()}
              {redoTool()}
            </ToolGroup>
            <Show when={props.placement !== "compare" && (items().length > 0 || readOnlyWhy())}>
              <ToolSep />
            </Show>
          </Show>
          {/* Compare edits nothing, so it never says what can be edited (once a row of a phone held that one icon). */}
          <Show when={props.placement !== "compare"}>
            <CapabilityDisclosure items={items()} readOnlyWhy={readOnlyWhy()} />
          </Show>
        </ChromeTools>
      </Show>
      {/* A phone's top bar keeps the file's Undo and Redo while there is a step to walk: its strip is at the foot. */}
      <Show when={!compact() && phase() === "ready" && owns() && phone() && showHistory() && ((state()?.staged ?? 0) > 0 || (state()?.redo ?? 0) > 0) ? host?.navMount?.() : null} keyed>
        {(el) => (
          <Portal mount={el}>
            <ToolGroup label={t("deliverables.edit.history")} class="dlv-nav-history">
              {undoTool()}
              {redoTool()}
            </ToolGroup>
          </Portal>
        )}
      </Show>

      <Show when={conflict()}>
        <p class="dlv-notice dlv-office-conflict dlv-save-notice" role="alert">
          <span>{SESSION_WORDS.conflict}</span>
          <span class="dlv-notice-actions">
            {/* The tool pressed may be gone with the bar's tools (Review 1 M3): focus lands on the first way out, not the page. */}
            <button type="button" class="dlv-retry" ref={(el) => queueMicrotask(() => (!document.activeElement || document.activeElement === document.body) && el.focus({ preventScroll: true }))} onClick={downloadMine}>
              {OFFICE_WORDS.keepCopy}
            </button>
            <button type="button" class="dlv-retry" onClick={() => void discard()}>
              {OFFICE_WORDS.discard}
            </button>
          </span>
        </p>
      </Show>
      <Show when={held() && !conflict()}>
        <p class="dlv-notice dlv-office-held" role="status">
          <span>{SESSION_WORDS.held}</span>
          <span class="dlv-notice-actions">
            <button type="button" class="dlv-link" onClick={() => void retryHeld()}>
              {OFFICE_WORDS.tryAgain}
            </button>
            <button type="button" class="dlv-link" onClick={() => void discardHeld()}>
              {OFFICE_WORDS.discardHeld}
            </button>
          </span>
        </p>
      </Show>
      <Show when={!conflict() && notice()}>
        <p class={["dlv-notice", { "dlv-office-failed": failed(), "dlv-save-notice": failed() }]} role={failed() ? "alert" : "status"}>
          <span>{notice()}</span>
          <span class="dlv-notice-actions">
            {/* A save that failed: tried again now, open drafts first; nothing saves by itself until then or the next edit. */}
            {/* Never dismissed into a dead end: a failed save keeps its Retry; any other notice is dismissed. */}
            <Show
              when={failed()}
              fallback={
                <button type="button" class="dlv-link" onClick={() => setNotice(null)}>
                  {OFFICE_WORDS.dismiss}
                </button>
              }
            >
              <button type="button" class="dlv-retry" onClick={retry}>
                {OFFICE_WORDS.retry}
              </button>
            </Show>
          </span>
        </p>
      </Show>
      <Show when={props.placement === "compare" && diff()}>
        {(d) => (
          <details class="dlv-office-diff">
            <summary>
              {OFFICE_WORDS.changes}
              <span class="dlv-office-diff-sum"><bdi dir="ltr">{d().summary}</bdi></span>
              {/* It opens: the list of what changed is under it. */}
              <Ic i="i-down" class="ic dlv-office-diff-i" />
            </summary>
            <ul>
              <For each={d().changes.slice(0, 50)}>
                {(c) => {
                  const line = changeLine(c);
                  return (
                    <li>
                      <bdi dir="ltr"><strong>{line.where}</strong> {line.what}</bdi>
                    </li>
                  );
                }}
              </For>
            </ul>
            <Show when={d().truncated || d().changes.length > 50}>
              <p class="dlv-office-diff-more"><bdi dir="ltr">{t("deliverables.office.andMore", { n: String(Math.max(0, (d().total_changes ?? d().changes.length) - Math.min(50, d().changes.length))) })}</bdi></p>
            </Show>
          </details>
        )}
      </Show>

      <Switch>
        <Match when={phase() === "error"}>
          <p class="dlv-state" role="alert">
            {error() || OFFICE_WORDS.openFailed}
          </p>
        </Match>
        <Match when={phase() === "dropped"}>
          <FallbackCard {...props} said={{ icon: "i-fault", why: DROPPED.title, next: DROPPED.detail, action: { label: OFFICE_WORDS.tryAgain, run: reread } }} />
        </Match>
        <Match when={phase() === "opening"}>
          <Streaming
            name={props.deliverable.name}
            progress={progress()}
            onCancel={() => cancelRead?.()}
            inline={compact()}
            wait={
              <div class="dlv-state" role="status" aria-label={OFFICE_WORDS.opening}>
                <span class="dlv-skel" />
                <span class="dlv-skel" />
                <span class="dlv-skel" />
              </div>
            }
          />
        </Match>
        <Match when={phase() === "unread"}>
          <FileTile
            kind={deliverableExt(props.deliverable).toUpperCase() || "Office"}
            size={unread().size ?? props.revision?.byte_size ?? null}
            inline={compact()}
            action={unread().load ? { label: t("deliverables.open.loadFile"), run: reread } : undefined}
          />
        </Match>
        <Match when={kind() === "xlsx"}>
          <SpreadsheetEditor {...props} api={api} compact={compact()} strip={strip} />
        </Match>
        <Match when={kind() === "docx"}>
          <DocumentEditor {...props} api={api} compact={compact()} strip={strip} />
        </Match>
        <Match when={kind() === "pptx"}>
          <PresentationEditor {...props} api={api} compact={compact()} />
        </Match>
        <Match when={unopened()}>{(why) => <FallbackCard {...props} said={unopenedSaid(why())} />}</Match>
      </Switch>
    </div>
  );
}
