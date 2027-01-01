// Notice Focus (DELIVERABLES_UNIFIED_SPEC 11.5): a notice that delivers deliverables, on the Inbox's own screen
// at `#/inbox/notice/<id>`. A notice asks nothing: nothing here approves or rejects. Back (to where it was opened from, else Inbox), the notice's
// title with Open thread, Copy ID and More in its row (More for a notice of one file: Open in Files, Pin to sidebar on the
// notice's own project, and Copy ID again), then the chip Delivered (only where it delivers something: a plain notice opens
// here too, from its chip or beside the Inbox's list) and where it came from (its project and thread, Files when it delivers
// several, when), its words past the title in the reading face, its links (`notice_post` `links`, one link card each), then
// every file it delivers (1 to 12, in the order pinned), each delivered as an ask's pin is shown. A notice of several keeps Open
// in Files and Pin to sidebar on each file's own More. When a file moved on since, a cue and a way to compare over it:
// never a gate. The foot holds two actions only: Dismiss (back to the Inbox, with Undo; it asks first while anything
// waits on any file) and, with a file to start from, Start thread (a new thread's composer about the file, "Not sent",
// carrying what was written on it here once the member presses Start; the thread that made the file is left as it was; for several files in the
// column, one thread about all of them). A notice a thread posted takes notes, replies and edits back to that thread:
// each file's tray sends them ("Send updates to thread", the one primary while anything waits, in the column and
// Expanded alike), and Start thread reads Start new thread beside it.
//
// In the Inbox's list the same files are the notice's card (`NoticeCard`): its first file's name, `Rev 6, delivered`
// (`+N more` for several), and that file cropped. It opens Notice Focus; nothing opens over the list.

import { inboxBeside, inboxWide } from "../shell/inboxSplit";
import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack, type Accessor } from "solid-js";
import { inboxPlace, inboxScopeOf } from "./inboxScope";
import { backToList, openAsk } from "./openAsk";
import { noticeBeside, noticeSteps } from "./focusQueue";
import { RQ_OWN_KEYS, RQ_POPUPS, inPath } from "./reviewQueue";
import { isTypingActive } from "../shell/typing";
import { Portal, type JSX } from "@solidjs/web";
import { hasFeature } from "../features";
import { FileTabs } from "./FileTabs";
import { collapseExpandedAsk, expandAsk, expandedFromSplit, isAskExpanded } from "./askExpand";
import { SingleAskFocusBar } from "./ReviewQueueBar";
import { lineReady, link, the, useRow } from "../sync";
import { canMessageThread } from "../thread/messageable";
import { PAGE_LIMIT, seekPages } from "../paging";
import type { Row } from "@pill/sync";
import { discussBrief, go, goBack, phone, place } from "../route";
import { climb } from "../shell/breadcrumbs";
import { ScreenTrail } from "../shell/ScreenTrail";
import { useCrumbName } from "../shell/crumbNames";
import { toast } from "../kit/Toast";
import { Confirm } from "../kit/Sheet";
import { Words } from "../md/Words";
import { ago } from "../kit/say";
import { CopyIdButton } from "../CopyId";
import { copyEntityId } from "../clipboard";
import { Ic, str } from "../ui";
import { Menu, type MenuLine } from "../kit/Menu";
import { getDeliverable, listRevisions, onDeliverableChanged, readManyPins, readPins } from "../deliverables/hubBridge";
import { glyphFor } from "../deliverables/library";
import { readStartFacts } from "../deliverables/readStartFacts";
import type { StartFacts } from "../deliverables/startFacts";
import { queuedReplies, repliesToSend } from "../deliverables/replyQueue";
import { deliverableBrief, noticeFilesBrief } from "../deliverables/threadBrief";
import { DeliverableView, type DeliverableLoaded } from "../deliverables/DeliverableView";
import { useNearViewport } from "../deliverables/viewport";
import { CropWait, releaseCardWord } from "../thread/DeliverableCard";
import { isReleaseDeliverable } from "../deliverables/release/releaseTypes";
import { isPullRequestDeliverable, prCardWord } from "../deliverables/pullRequest/prTypes";
import { PrLiveCard } from "../deliverables/pullRequest/PrLiveCard";
import { prCardHidden } from "../deliverables/pullRequest/prFeature";
import { providerNameOf } from "../deliverables/providerUrl";
import type { DeliverablePlacement } from "../deliverables/adapterContract";
import { placementCloses } from "../deliverables/surfaceModel";
import { stepHold, type FileSiblings, type StepBy, type StepDir } from "../deliverables/FileSteps";
import { guardInPlace } from "../deliverables/inPlaceLeave";
import type { DeliverablePinRecord, DeliverableRecord, DeliverableRevisionRecord } from "../deliverables/types";
import type { DeliverablePending, DeliverableSaveCheck } from "../deliverables/DeliverableSurface";
import { filesPlaceAt } from "../files/threadFile";
import { sizeWords } from "../files/progress";
import { decideLowBandwidth } from "../lowBandwidth";
import { useViews } from "../views/data";
import { deliverablePinState, pinOf } from "../views/model";
import { toggleDeliverablePin, unpinRow } from "../views/pins";
import { KEEP_LIVE, letFocusGo, PinFrame } from "./PinFrame";
import { PINS_SLOW_MS, livePinOf, noticePinModel, noticePinsWords, pinsExpected, pinsShown, samePin, type NoticePinModel } from "./askPin";
import { PinsFailed, PinsWait } from "./PinsWait";
import { noticeLead } from "./rowAnswer";
import { To } from "./AskOrigin";
import { ProjectTag } from "./Provenance";
import { CommentButton, NoticeCommentBox, createNoticeComment } from "./NoticeCommentBox";
import { dismissNotice, noticeAboutNamed, noticeTitle } from "./noticeDismiss";
import { noticeSheetParts } from "./mobileInbox";
import { LinkCard } from "./LinkCard";
import { NewDeviceCard, NewDeviceNote, useNewDevice } from "./NewDeviceCard";
import { SignOutNewDevice, useDismissBlock } from "./SignOutNewDevice";
import { linkName, noticeAsk, noticeLinks, noticePrimaryLink, safeWeb } from "./noticeAttachments";
import { dayClock, fullTime, isoTime } from "../times";
import { fetchNotice, isPastNotice, keptNotice } from "./noticeRow";
import "./ask-view.css";
import "./askFoot";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import "../i18n/catalogs/en/inbox";
import "./ask-expand.css";
import "./ask-stage.css";

/** The notice's first line, as its title in plain words (kept with the dismissal's toast, which says it). */
export { noticeTitle };

/**
 * What the notice says past its title, as its sheet draws it (`noticeSheetParts`): the text with its title's line taken
 * out, and a title cut short going on at its top, so no words are said twice and none are lost. A notice of one line is
 * all title, and says nothing more under it.
 */
export function noticeBody(text: string): string {
  return noticeSheetParts(text).body;
}

/** A finger reads this screen: a phone, or a primary coarse pointer at any width (an iPad). No tooltip to ask there. */
export const finger = (): boolean => phone() || (typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches);

/**
 * Notices' pins as the Inbox's list reads them: every row that asks in the same turn is one read
 * (`deliverables.pins { notices }`, at most 50 at a time), never one read per notice. Each notice's files come whole, in
 * the order pinned (1 to 12); none when it pins nothing. A read that fails says so, never that there are none.
 */
let waiting: Array<{ notice: string; done: (p: readonly DeliverablePinRecord[]) => void; failed: (why: unknown) => void }> = [];
const PINS_AT_ONCE = 50;
const NO_PINS: readonly DeliverablePinRecord[] = Object.freeze([]);
export function pinsOfNotice(notice: string): Promise<readonly DeliverablePinRecord[]> {
  return new Promise((done, failed) => {
    waiting.push({ notice, done, failed });
    if (waiting.length > 1) return;
    queueMicrotask(() => {
      const now = waiting;
      waiting = [];
      for (let i = 0; i < now.length; i += PINS_AT_ONCE) {
        const part = now.slice(i, i + PINS_AT_ONCE);
        const notices = [...new Set(part.map((w) => w.notice))];
        readManyPins({ notices }).then(
          (r) => {
            const by = new Map<string, readonly DeliverablePinRecord[]>();
            for (const read of r.pins ?? []) if (read.subject?.kind === "notice") by.set(read.subject.notice, read.deliverables ?? NO_PINS);
            for (const w of part) w.done(by.get(w.notice) ?? NO_PINS);
          },
          (why) => {
            for (const w of part) w.failed(why);
          },
        );
      }
    });
  });
}

/** Whether two reads of a notice's pins say the same: the same files, each to the last field the block draws (`samePin`). */
export const samePins = (a: readonly DeliverablePinRecord[], b: readonly DeliverablePinRecord[]) => a.length === b.length && a.every((p, i) => samePin(p, b[i]!));

/**
 * A notice's pins, every file in the order pinned, read again when `again` changes (a file's head moved here) or
 * `pinsKey` does (a pin that landed while the notice is open, pushed by sync with its row). The very same list is kept
 * while nothing in it changed, so nothing is drawn again; files shown stay while they are read again, and when that read
 * fails. Undefined while first read; none (`NO_PINS`) when it pins nothing, or the first read failed (`failed`, and
 * `retry` reads again).
 */
function usePins(notice: () => string, many = false, again: () => number = () => 0, rowRev: () => unknown = () => undefined, pinsKey: () => unknown = () => 0) {
  const [pins, setPins] = createSignal<readonly DeliverablePinRecord[] | undefined>(undefined, { ownedWrite: true });
  // Under way from the start (the read below runs on mount): a count already synced draws the place on frame 0.
  const [reading, setReading] = createSignal(true, { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [slow, setSlow] = createSignal(false, { ownedWrite: true });
  const [retried, setRetried] = createSignal(0, { ownedWrite: true });
  /** Try again's read is under way: its place is drawn at once, and focused. */
  const [retrying, setRetrying] = createSignal(false, { ownedWrite: true });
  let asked = 0;
  /** Bumped when a pinned file is said changed anywhere in the app (`deliverableBus.ts`): the pins are read again. */
  const [changed, setChanged] = createSignal(0, { ownedWrite: true });
  // The notice's own row revision: a pin made again on it (V2 over V1) moves it, and the pins are read again at once. A
  // memo, so a row read again at the same revision reads nothing (`engineering/solid-2-ui-hazards` §1).
  const rev = createMemo(() => String(rowRev() ?? ""));
  createEffect(
    () => [notice(), link(), again(), rev(), changed(), pinsKey(), retried()] as const,
    ([id]) => {
      const at = ++asked;
      setReading(true);
      setFailed(false);
      setSlow(untrack(retrying));
      const timer = setTimeout(() => at === asked && setSlow(true), PINS_SLOW_MS);
      (many ? pinsOfNotice(id) : readPins({ notice: id }).then((r) => r.deliverables ?? NO_PINS)).then(
        (all) => {
          if (at !== asked) return;
          clearTimeout(timer);
          setReading(false);
          setRetrying(false);
          setPins((was) => (was && samePins(was, all) ? was : all));
        },
        () => {
          if (at !== asked) return;
          clearTimeout(timer);
          setReading(false);
          setRetrying(false);
          // Files shown stay (the line dropped on a read again); none yet: the read failed.
          if ((untrack(pins)?.length ?? 0) > 0) return;
          setPins(NO_PINS);
          setFailed(true);
        },
      );
      return () => clearTimeout(timer);
    },
  );
  const pinnedIds = createMemo(() => (pins() ?? NO_PINS).map((p) => p.deliverable).join("\n"));
  createEffect(pinnedIds, (ids) => {
    if (!ids) return undefined;
    const stops = ids.split("\n").map((id) => onDeliverableChanged(id, () => setChanged((n) => n + 1)));
    return () => stops.forEach((stop) => stop());
  });
  const retry = () => {
    setRetrying(true);
    setRetried((n) => n + 1);
  };
  return Object.assign(pins, { reading, failed, slow, retrying, retry });
}

/** What Start thread carries about the file: as the file told it on load, or as read for Start (`readStartCarried`). */
type StartCarried = StartFacts & { revision?: DeliverableLoaded["revision"] };

/** What waits on a file, read from the hub for a Start pressed before the file told it: null when the read fails. */
function readStartCarried(id: string): Promise<StartCarried | null> {
  return readStartFacts(id)
    .then((f) => (f ? { ...f, revision: f.head } : null))
    .catch(() => null);
}

/** The keys that step from a notice beside the list, and which way. */
const STEPS: Readonly<Record<string, 1 | -1 | undefined>> = { j: 1, k: -1 };
/** The notice a key stepped to, till it is drawn and takes the keyboard. */
let steppedTo: string | null = null;

export function NoticeView(props: { id: string }): JSX.Element {
  const held = useRow("notice", () => props.id);
  // A notice the working set does not hold (an older one, opened by its link): read from the Inbox's pages, a few at
  // most, before it is said not to be found (Wave S3b). Drawn from the page itself when the copy could not take it.
  const [fetched, setFetched] = createSignal<Row | null>(null, { ownedWrite: true });
  const [seeking, setSeeking] = createSignal(false, { ownedWrite: true });
  let sought = "";
  // Once the line is ready (the engine's own word, never a resume's quieted status): before, the pages it reads could
  // not be taken. Through a memo: an effect runs again on every run of its compute, even for the same key.
  const seekKey = createMemo(() => (held() === null && lineReady() ? `${link()}\u0000${props.id}` : ""));
  createEffect(
    seekKey,
    (key) => {
      if (!key || key === sought) return;
      const id = props.id;
      let live = true;
      setSeeking(true);
      // The hub's record first, in one read (a past notice too: dismissed, withdrawn or superseded, as Inbox History
      // opens it); else the Inbox's pages, as before the record was read here.
      const seek = () =>
        seekPages(
          (after) => the().noticesPage({ limit: PAGE_LIMIT, ...(after ? { after } : {}) }),
          (rows) => rows.find((r) => r.kind === "notice" && r.row?.id === id)?.row ?? null,
        );
      // A past notice read before is drawn at once (once past, it stays past); the record is read afresh either way, as a
      // kept copy may say active what was dismissed since.
      const had = keptNotice(id);
      if (had) setFetched(() => had);
      void fetchNotice(id)
        .then((row) => row ?? seek(), () => seek())
        .then((row) => {
          if (!live) return;
          // Sought to the end: not sought again on this line. One cut short (the line went from under it) is sought
          // again at its next ready edge.
          sought = key;
          setFetched(() => row);
        })
        .catch(() => {})
        .finally(() => live && setSeeking(false));
      return () => {
        live = false;
        setSeeking(false);
      };
    },
  );
  // Undefined (Loading) while the pages are read; the notice the copy holds, else the one a page gave.
  const notice = (): Row | null | undefined => {
    const h = held();
    if (h !== null) return h;
    const f = fetched();
    return f && str(f.id) === props.id ? f : seeking() ? undefined : null;
  };
  /** The one link it is for, where Pill wrote it (`noticePrimaryLink`): the foot's first action, Dismiss then a plain one. */
  const primary = createMemo(() => noticePrimaryLink(notice()));
  /** Its links (`notice_post` `links`), drawn as link cards: only `https://` and `http://` (`noticeLinks`); none when the foot has it. */
  const links = createMemo(() => (primary() ? [] : noticeLinks(notice())));
  const at = () => Number(notice()?.at ?? 0) || null;
  /** No longer active (dismissed, withdrawn or superseded): read only, opened from Inbox History or an old link. */
  const past = () => isPastNotice(notice());
  /** Bumped when a file's head moves here (a save): the pins are read again in the background (`#16423`). */
  const [again, setAgain] = createSignal(0, { ownedWrite: true });
  /**
   * How many files the notice pins, as its synced row says (`pinsExpected`): undefined when not known. With `pins_rev`,
   * one key through a memo: the pins are read again when they move (as on the notice's own revision, `held()?.rev`).
   */
  const pinsCount = createMemo(() => pinsExpected(notice()?.pinned_deliverables_count));
  const pinsRev = createMemo(() => Number(notice()?.pins_rev ?? 0));
  const pinsKey = createMemo(() => `${pinsRev()}|${pinsCount() ?? ""}`);
  /** Every file the notice delivers, in the order pinned (1 to 12); undefined while first read. */
  const pins = usePins(() => props.id, false, again, () => held()?.rev, pinsKey);
  /** The files' block before they are read: their place, the read failed, or nothing (`pinsShown`). */
  const pinState = () => pinsShown({ files: (pins()?.length ?? 0) > 0, reading: pins.reading(), failed: pins.failed(), slow: pins.slow(), expected: pinsCount() });
  /** No file yet to name: not read yet, read again with none shown, or its read failed (a known none is not pending). */
  const pinPending = () => !pins()?.length && pinsCount() !== 0 && (pins() === undefined || pins.reading() || pins.failed());
  /** It delivers something: files read, or said by its row before they are. Never a plain notice. */
  const delivers = () => (pins()?.length ?? 0) > 0 || (pinsCount() ?? 0) > 0;
  /** Its one file, when it delivers exactly one: the head's More and the foot's Start thread then speak for it. */
  const sole = () => (pins()?.length === 1 ? pins()![0]! : null);
  const many = () => (pins()?.length ?? 0) > 1;
  /** What each file told on load, by deliverable. */
  const [loaded, setLoaded] = createSignal<ReadonlyMap<string, DeliverableLoaded>>(new Map(), { ownedWrite: true });
  const loadedOf = (id: string) => loaded().get(id) ?? null;
  /** The pin as the file is here (`livePinOf`): a save here is a change since delivery at once, with no read again. */
  const live = (p: DeliverablePinRecord) => livePinOf(p, loadedOf(p.deliverable), null).pin;
  /** Each file's head as last told, to know when it moved. */
  const seenHeads = new Map<string, string | null>();
  const onLoaded = (id: string, l: DeliverableLoaded) => {
    const head = l.head?.id ?? null;
    const moved = seenHeads.has(id) && seenHeads.get(id) !== head;
    seenHeads.set(id, head);
    setLoaded((m) => new Map(m).set(id, l));
    if (moved) setAgain((n) => n + 1);
  };
  /** The file open over the window (Expanded, Compare, Full screen), by deliverable, and how: one at a time. */
  const [open, setOpen] = createSignal<{ deliverable: string; placement: DeliverablePlacement } | null>(null, { ownedWrite: true });
  const placementOf = (id: string): DeliverablePlacement => (open()?.deliverable === id ? open()!.placement : "panel");
  /** The file open over the window, else none. */
  const opened = () => {
    const o = open();
    return o ? (pins()?.find((p) => p.deliverable === o.deliverable) ?? null) : null;
  };
  // The page's own foot has no reply line while a file is over the window: its height then, kept, so the page behind is as
  // long as it was and Back finds it scrolled where it was (as `.akp-hold` keeps the file's).
  let footBar: HTMLDivElement | undefined;
  const [footHeld, setFootHeld] = createSignal(0, { ownedWrite: true });
  const openOver = (to: { deliverable: string; placement: DeliverablePlacement }) => {
    if (!opened()) setFootHeld(footBar?.getBoundingClientRect().height ?? 0);
    setOpen(to);
  };
  /** The file the page speaks for: the one open over the window, else its one file; none in the column of several. */
  const focus = () => opened() ?? sole();
  /** The notice's title and body as its sheet reads them: one read of its words for the head and the body alike. */
  const parts = createMemo(() => noticeSheetParts(str(notice()?.text)));
  // Dismissed, it leaves the device's copy: a crumb and a Back to it read the title said here.
  useCrumbName(
    (id) => ({ kind: "needs", notice: id }),
    () => [str(notice()?.id), parts().title],
  );
  const fromThread = () => str((notice()?.from as { thread?: unknown } | undefined)?.thread) || str(notice()?.thread) || (sole() ? loadedOf(sole()!.deliverable)?.deliverable.thread : null) || null;
  const thread = useRow("thread", fromThread);
  /** The thread the notice itself names (who posted it, else what it is about), never a file's. */
  const noticeThread = () => str((notice()?.from as { thread?: unknown } | undefined)?.thread) || str(notice()?.thread) || null;
  const noticeThreadRow = useRow("thread", noticeThread);
  /**
   * Where each file's tray sends what waits: the notice's own thread while it is there and of the file's project (as the
   * record takes a note's thread, `thread_named`), so Send, Comment and Open thread name one thread; else the file's
   * own thread (a notice posted from another project, or by a thread since removed). None of either: nothing sends back.
   */
  const sendBackThreads = createMemo((): ReadonlyMap<string, string | null> => {
    const named = noticeThread();
    const row = noticeThreadRow();
    const by = new Map<string, string | null>();
    for (const [id, l] of loaded()) {
      const own = l.deliverable.thread ?? null;
      if (named && row && (str(row.project) || null) === (l.deliverable.project ?? null)) by.set(id, named);
      else by.set(id, own);
    }
    return by;
  });
  const sendBackThread = (id: string): string | null => sendBackThreads().get(id) ?? null;
  /**
   * Where notes on a picture in the notice's words go: the draft of the thread its one file sends back to (else the one
   * it came from), while that thread takes messages; none, the picture is only shown.
   */
  const noteThreadId = () => (sole() ? sendBackThread(sole()!.deliverable) : null) ?? fromThread();
  const noteThreadRow = useRow("thread", noteThreadId);
  const noteThreadRole = useRow("role", () => str(noteThreadRow()?.role) || null);
  const picturesNoteTo = (): string | null => {
    const t = noteThreadRow();
    const r = noteThreadRole();
    return canMessageThread(t, r && str(r.id) === str(t?.role) ? r : undefined) ? str(t?.id) || null : null;
  };
  const seqOf = (id: string, rev: string | undefined) => (rev ? loadedOf(id)?.revisions.find((r) => r.id === rev)?.seq : undefined);
  /**
   * What waits on each mounted file as its own tray says it, live (`pendingCheck`): a send, a draft or a refusal shows
   * at once, where `loaded` follows only the hub's next read. A file not drawn (yet) has none, and `loaded` answers.
   */
  const [pending, setPending] = createSignal<ReadonlyMap<string, DeliverablePending>>(new Map(), { ownedWrite: true });
  const onPending = (id: string, p: DeliverablePending | null) =>
    void setPending((m) => {
      const next = new Map(m);
      if (p) next.set(id, p);
      else next.delete(id);
      return next;
    });
  /** What waits on a file here: the member's drafts and the replies queued. */
  const waitingHere = (id: string) => (loadedOf(id)?.drafts ?? 0) + queuedReplies(id).size;
  /** What Start thread takes of it, as its brief counts it: a reply on one of those drafts stays (`repliesToSend`). */
  const startTakes = (id: string) => (loadedOf(id)?.drafts ?? 0) + repliesToSend(id, loadedOf(id)?.draftIds ?? []);
  /**
   * What waits goes back to the thread the notice came from: each file's tray sends it there ("Send updates to thread",
   * the one primary while anything waits), and Dismiss steps back beside it while any file holds something.
   */
  const sendsBackOf = (id: string) => !!sendBackThread(id) && (pending().get(id)?.waiting() ?? (waitingHere(id) > 0 || !!loadedOf(id)?.edits));
  const sendsBack = () => (pins() ?? []).some((p) => sendsBackOf(p.deliverable));
  const modelOf = (p: DeliverablePinRecord) => {
    const l = live(p);
    // Start's words follow the send-back thread once the file is read; before, the notice's own thread names them (the
    // send-back thread needs the file's project), so a notice a thread posted reads Start new thread from first paint.
    const sendsTo = loadedOf(p.deliverable) ? sendBackThread(p.deliverable) : fromThread();
    return noticePinModel({ pin: l, pinnedSeq: seqOf(p.deliverable, p.revision), headSeq: seqOf(p.deliverable, l.head_revision), drafts: startTakes(p.deliverable), fromThread: !!sendsTo });
  };
  /** The file's address in Files; none for a path that can't be made whole (its thread's folder not known). */
  const inFilesOf = (id: string) => {
    const d = loadedOf(id)?.deliverable;
    return d?.source?.kind === "node" ? filesPlaceAt(d.thread ?? null, d.source.path, d.source.node) : null;
  };
  const inbox = () => inboxPlace(inboxScopeOf(place()));
  /** Back: to the screen the notice was opened from (a thread, a search), else its Inbox. Beside the list, it closes. */
  const toInbox = () => void (inboxBeside() ? backToList() : goBack(inbox()));
  // Beside the list, J and K step to the next notice and the one before, as they step an ask's, and Escape closes it as
  // the sheet it opened in did: never one typed in a field, on a menu, a dialog or a toast, nor on a file shown larger
  // (its own steps back to the notice). J and K pressed in a file are the file's own.
  onSettled(() => {
    const onKey = (e: KeyboardEvent) => {
      const by = STEPS[e.key.toLowerCase()];
      if ((e.key !== "Escape" && !by) || e.defaultPrevented || e.isComposing || (!inboxBeside() && !(expanded() && !by)) || (open() && open()!.placement !== "panel")) return;
      const t = (e.composedPath?.()[0] ?? e.target) as HTMLElement | null;
      if (t && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName))) return;
      if (inPath(e, RQ_POPUPS) || inPath(e, KEEP_LIVE)) return;
      if ([...document.querySelectorAll<HTMLElement>('[aria-modal="true"], dialog[open], [role="menu"]')].some((d) => d.getClientRects().length > 0)) return;
      if (by && (e.metaKey || e.ctrlKey || e.altKey || isTypingActive() || inPath(e, RQ_OWN_KEYS))) return;
      e.preventDefault();
      if (by) void step(by);
      else if (expanded()) leaveExpanded();
      else toInbox();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
  /**
   * The project the notice came from, as the Inbox files it (`noticeProjectOf`, noticeProject.ts): the one it names, else
   * that of its thread (who posted it, else the one it is about), never a file's thread's. Null for a notice of Home.
   */
  const originProject = () => str(notice()?.project) || str(noticeThreadRow()?.project) || null;
  /** Where Open thread goes: the notice's project, else that of the thread it opens (its one file's, when it names none). */
  const threadPlace = () => originProject() || str(thread()?.project) || place().project;
  /** The thread the notice came from, in the notice's own project (from Home's Inbox too), as its sheet opens it. */
  const openThread = (t: string) => go({ project: threadPlace(), screen: { kind: "thread", id: t } }, { via: "jump" });
  const openInFiles = (f: { node: string; path: string }) => go({ project: null, screen: { kind: "files", node: f.node, path: f.path } }, { via: "jump" });
  // Pin to sidebar (Sidebar Pages S4): on the sidebar of the project the notice came from, wherever it was opened (Home's
  // Inbox too), whatever project the file itself names; a notice of no project pins to the file's own, else Home's.
  const views = useViews();
  const pinScope = (id: string) => originProject() || loadedOf(id)?.deliverable.project || null;
  const sidebarPinRow = (id: string) => pinOf(views(), id, pinScope(id));
  /**
   * Before the file is read, whether it is archived is not known: a pin row hidden or suggested (put back in place,
   * which never asks) waits for it; no row (the hub's pin refuses an archived file) and Unpin never wait.
   */
  const sidebarPin = (id: string) => {
    const row = sidebarPinRow(id);
    const l = loadedOf(id);
    return deliverablePinState(row, l ? !!l.deliverable.archived : !!row && row.status !== "pinned");
  };
  /** One pin or unpin at a time per file: a second press while the first is on the wire does nothing. */
  const pinning = new Set<string>();
  const toggleSidebarPin = (id: string, pinned: boolean) => {
    const sp = sidebarPin(id);
    if (!sp || pinning.has(id) || (pinned && sp.disabled)) return;
    pinning.add(id);
    void toggleDeliverablePin(views, id, pinScope(id), pinned).finally(() => void pinning.delete(id));
  };
  /**
   * The head's More, beside Open thread and Copy ID: for a notice of one file, Open in Files and Pin to sidebar, and Copy
   * ID with them. A notice of several keeps the first two on each file's own bar, never one in the head that could mean
   * any of them; with neither there is no More, as Copy ID stands in the row already.
   */
  const menuItems = createMemo<MenuLine[]>(() => {
    const items: MenuLine[] = [];
    const one = sole();
    if (!one) return items;
    if (inFilesOf(one.deliverable)) items.push({ value: "files", label: t("asks.not.openFiles"), icon: "i-folder" });
    const sp = sidebarPin(one.deliverable);
    if (sp) items.push({ value: "pin-sidebar", label: sp.pinned ? t("asks.not.unpin") : t("asks.not.pin"), icon: "i-pin", disabled: sp.disabled });
    if (items.length) items.push({ value: "copy", label: t("asks.copyId"), icon: "i-copy" });
    return items;
  });
  const onMenuSelect = (value: string) => {
    const one = sole();
    const f = one ? inFilesOf(one.deliverable) : null;
    if (value === "copy") void copyEntityId("notice", props.id);
    else if (value === "files" && f) openInFiles(f);
    else if (value === "pin-sidebar" && one) {
      const sp = sidebarPin(one.deliverable);
      if (sp) toggleSidebarPin(one.deliverable, !sp.pinned);
    }
  };
  /** Each mounted file's close steps (`closeCheck`), by deliverable: gone with its surface. */
  const checks = new Map<string, () => Promise<boolean>>();
  /** Each mounted file's save state as its own send reads it (`saveCheck`): null when clean. Gone with its surface. */
  const saves = new Map<string, DeliverableSaveCheck>();
  /** Every mounted file's close steps, one after another: false as soon as one is kept back by the person. */
  const closeAll = async () => {
    for (const check of [...checks.values()]) if (!(await check())) return false;
    return true;
  };
  /**
   * The next notice of the list, or the one before, in this one's place (its entry too, so Close leaves the list alone):
   * once every file's close steps have run, as Dismiss runs them, so an edit not yet saved is never left behind.
   */
  const step = async (by: 1 | -1) => {
    const next = noticeBeside(props.id, by);
    if (!next || closing) return;
    closing = true;
    try {
      if (!(await closeAll())) return;
    } finally {
      closing = false;
    }
    if (!alive || !inboxBeside()) return;
    steppedTo = next;
    go(inboxPlace(inboxScopeOf(place()), { notice: next }), { replace: true });
  };
  // Stepped to with a key: the keyboard goes to its title once it is drawn, as an ask stepped to takes it, never left on
  // the row or the control of the one before. Never waiting for its files, which come after it on a slow line: by then
  // the keyboard may be in its comment.
  createEffect(
    () => !!notice(),
    (drawn) => {
      if (!drawn || steppedTo !== props.id) return;
      steppedTo = null;
      queueMicrotask(() => document.getElementById(`akn-${props.id}-h`)?.focus({ preventScroll: true }));
    },
  );
  const dismissNow = () => {
    setDismissing(false);
    const n = notice();
    dismissNotice(props.id, n ? noticeAboutNamed(n, noticeThreadRow()) : undefined);
    toInbox();
  };
  /**
   * Dismiss asks first while something here waits for the thread on any file (notes, replies, edits held for the one
   * send): those stay on the file, unsent, and nothing would say so once the notice is gone. Every file's own close
   * steps run before (as Back and Escape run them): edits staged in an Office file and not yet saved are saved first,
   * or, kept back by the person, nothing is dismissed. Saved, they wait for the thread like any other, so Dismiss asks
   * about them too. A send still on its way is waited for (`settled`): one refused is asked about, never left behind,
   * and so is one with no answer in time. Keep (or Escape) gives the focus back to the Dismiss that asked: the confirm's
   * own (kit `useOpener`).
   */
  const [dismissing, setDismissing] = createSignal(false, { ownedWrite: true });
  let closing = false;
  const dismiss = async () => {
    if (closing) return;
    closing = true;
    const at = props.id;
    let landed = true;
    try {
      if (!(await closeAll())) return;
      landed = (await Promise.all([...untrack(pending).values()].map((p) => p.settled()))).every(Boolean);
    } finally {
      closing = false;
    }
    // Another notice opened here meanwhile is never the one dismissed.
    if (!alive || props.id !== at) return;
    if (!landed) return void setDismissing(true);
    if (!sendsBack()) return dismissNow();
    setDismissing(true);
  };
  const keepNotice = () => void setDismissing(false);
  /**
   * A phone's column keeps a file's tray here, in the page's foot beside Dismiss: in view at once, never under the foot
   * at the file's end. Only for a notice of one file: several keep each tray under its own file. Expanded draws it in
   * the file's own foot; a tablet and a desktop show it under the file.
   */
  const [trayMount, setTrayMount] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const trayHere = (id: string) => phone() && !many() && placementOf(id) === "panel";
  const title = () => noticeTitle(str(notice()?.text)) || null;
  /**
   * A new thread about the file, never the thread that made it: its composer opens carrying a brief about the file and
   * what waits on it here (the member's drafts, their edits, the replies queued), "Not sent". Nothing is made or sent
   * until the member presses Start there; the notes and replies go to the new thread then. Before the file is read, the
   * pin names it. A save not done (unsaved, in conflict, still saving) keeps the held edits back, as the file's own
   * Start thread does (`#22245` P2-1, `#25563` r3): read at once, never awaited, the thread starts without them and
   * they wait in the tray.
   */
  const openBrief = (id: string, l: StartCarried | null) => {
    const unsaved = saves.get(id)?.() ?? null;
    const p = pins()?.find((x) => x.deliverable === id);
    const d = l?.deliverable;
    const revision = p?.revision ?? l?.revision?.id ?? null;
    const seq = revision ? l?.revisions.find((r) => r.id === revision)?.seq : undefined;
    discussBrief(
      deliverableBrief({
        project: d?.project ?? (str(notice()?.project) || place().project || null),
        deliverable: id,
        name: d?.name ?? p?.name ?? "",
        revision: revision ? { id: revision, seq: seq ?? null } : null,
        notice: { id: props.id, title: title() },
        source: d?.source?.kind === "node" ? { node: d.source.node, path: d.source.path } : null,
        edits: unsaved ? null : (l?.edits ?? null),
        draftIds: l?.draftIds ?? [],
        queuedReplies: repliesToSend(id, l?.draftIds ?? []),
      }),
    );
  };
  /**
   * Several files in the column: one new thread about all of them, each named at the revision delivered. What waits on
   * a file stays with it (its tray sends it; Expanded, its own Start thread carries it).
   */
  const openFilesBrief = (all: readonly DeliverablePinRecord[]) =>
    discussBrief(
      noticeFilesBrief({
        project: str(notice()?.project) || originProject() || place().project || null,
        notice: { id: props.id, title: title() },
        files: all.map((p) => {
          const l = loadedOf(p.deliverable);
          const seq = seqOf(p.deliverable, p.revision);
          return { deliverable: p.deliverable, name: l?.deliverable.name ?? p.name ?? "", revision: p.revision ? { id: p.revision, seq: seq ?? null } : null };
        }),
      }),
    );
  /**
   * Pressed before the file told what it holds (its bytes still minting, or its machine away): what waits on it is read
   * from the hub first, never dropped (`itm_01MA5Y69P3ECQ5G36ZP61WA1YW`). One read at a time; a read that fails or
   * outlasts `START_READ_MS` opens the brief with what is known; none opens once Notice Focus is left.
   */
  const [starting, setStarting] = createSignal(false, { ownedWrite: true });
  let alive = true;
  onCleanup(() => void (alive = false));
  const startThread = () => {
    const p = focus();
    if (!p) {
      const all = pins() ?? [];
      if (all.length > 1) openFilesBrief(all);
      return;
    }
    const id = p.deliverable;
    const l = loadedOf(id);
    if (l) return openBrief(id, l);
    if (starting()) return;
    setStarting(true);
    const at = props.id;
    // `finally`: Start is pressable again whatever the read did (`itm_01MA6PWSN5KW9E1S3N1RWZ67M7` M1).
    void readStartCarried(id)
      .then((f) => {
        if (alive && props.id === at) openBrief(id, loadedOf(id) ?? f);
      })
      .finally(() => void (alive && setStarting(false)));
  };
  /** Start's words: the file it speaks for (`noticePinModel`), else the notice's own (several files in the column). */
  const startWords = () => {
    const p = focus();
    return p ? modelOf(p).actions[1] : fromThread() ? t("asks.not.newThread") : t("asks.not.startThread");
  };
  /** Its files in tabs, beside its words once expanded, and a reply line in its foot: where not offered, as before them. */
  const v2 = createMemo(() => hasFeature("asks_notices_ux_v2"));
  // ---- Several files: one at a time, by their tabs, as an ask's (`AskPin.tsx`) ----
  const tabbed = () => v2() && many();
  const [tab, setTab] = createSignal<string | null>(null, { ownedWrite: true });
  /** What a step from one file's bar carries to the next one's. */
  const fileStep = stepHold();
  /**
   * The next file over the window in this one's place, in its tab too (`AskPin`'s, the same): one frame lets go before the
   * other covers the page, or the first one's undo would leave the notice under the second live. Nothing is painted between.
   */
  const stepPin = (id: string, dir: StepDir, by: StepBy) => {
    const ids = (pins() ?? []).map((p) => p.deliverable);
    const next = ids[ids.indexOf(id) + dir];
    if (!next || open()?.deliverable !== id) return;
    fileStep.put(dir, by, next);
    setTab(next);
    setOpen(null);
    flush();
    letFocusGo();
    // From Compare the next file opens Expanded.
    setOpen({ deliverable: next, placement: "fullpage" });
    flush();
  };
  /** The notice's files, in their tabs' order, for the one open over the window. */
  const among = (id: string): FileSiblings | null => {
    if (open()?.deliverable !== id) return null;
    const all = pins() ?? [];
    const n = all.findIndex((p) => p.deliverable === id);
    if (n < 0) return null;
    return { at: n, total: all.length, counted: true, name: all[n]!.name ?? "", before: all[n - 1]?.name, after: all[n + 1]?.name, onStep: (dir, by) => stepPin(id, dir, by), heldStep: fileStep.heldFor(id) };
  };
  const fileAt = createMemo(() => ((ids) => [open()?.deliverable, tab()].find((id) => !!id && ids.includes(id)) ?? ids[0] ?? null)((pins() ?? []).map((p) => p.deliverable)));
  const looked = createMemo((was: ReadonlySet<string> = new Set()): ReadonlySet<string> => ((id) => (!id || was.has(id) ? was : new Set([...was, id])))(fileAt()));
  const filePanel = (id: string) => `akn-${props.id}-${id}`;
  // ---- Expanded (`askExpand.ts`), as an ask is: its files beside its words, the whole column theirs ----
  const expanded = () => isAskExpanded(props.id);
  const besideAgain = () => expanded() && expandedFromSplit() && inboxWide();
  /** The button pressed goes with the change: the keyboard to the title, or to the button that undoes it. */
  const keepFocus = (sel: string) =>
    void requestAnimationFrame(() => {
      if (!alive || (document.activeElement && document.activeElement !== document.body)) return;
      document.querySelector<HTMLElement>(`.main.akv[data-notice="${CSS.escape(props.id)}"] ${sel}`)?.focus({ preventScroll: true });
    });
  const expand = () => (expandAsk(props.id, { fromSplit: true }), keepFocus("h1"));
  const showBeside = () => (collapseExpandedAsk(), keepFocus(".akv-exp"));
  const leaveExpanded = () => (besideAgain() ? showBeside() : toInbox());
  /** A comment on the notice as a whole, back to the thread that posted it: never a note on its file. */
  const comment = createNoticeComment();
  /**
   * The foot: Dismiss, then, for a notice that delivers files, Start thread (Start new thread where the notice came from
   * a thread, whose own send is the file's tray), and the reply where a thread posted it. No Approve, no Reject. Drawn on
   * the page and, once a file is Expanded, in that file's own foot: the comment's field opens in whichever is in view
   * (`here`).
   */
  const replies = () => !past() && !!fromThread();
  /** The device the hub's notice says signed in, drawn as its card in place of the notice's words; null for any other notice. */
  const newDevice = useNewDevice(notice);
  /** The hub's notice of a new device, where it is not this device's to dismiss: no Dismiss, and why under its card. */
  const dismissal = useDismissBlock();
  const kept = () => (!past() && dismissal.known() ? dismissal.block(notice()) : null);
  /** `line`: the notice's own foot, where the reply is a line that is always there; else a file's foot over the window. */
  const actions = (here: boolean, line = false) => (
    <>
      <Show when={here && line && replies() && fromThread()}>
        {(t) => <NoticeCommentBox line to={str(thread()?.title) || undefined} comment={comment} notice={props.id} thread={t()} title={title() || (notice() ? noticeLead(notice()!) : "")} deliverableName={((p) => (p ? (loadedOf(p.deliverable)?.deliverable.name ?? p.name ?? null) : null))(sole())} />}
      </Show>
      <Show when={here && !line && comment.open() && fromThread()}>
        {(t) => {
          const p = focus();
          const name = p ? (loadedOf(p.deliverable)?.deliverable.name ?? p.name ?? null) : null;
          // By its notice, as the sheet's: a comment sent from there and refused once it went on here has its words here.
          return <NoticeCommentBox comment={comment} notice={props.id} thread={t()} title={title() || (notice() ? noticeLead(notice()!) : "")} deliverableName={name} />;
        }}
      </Show>
      <div class="akn-actions" role="group" aria-label={t("asks.notice")}>
        <Show when={primary()}>
          {(l) => (
            <a class={line && comment.draft().trim() ? "btn" : "btn pri"} href={safeWeb(l().url)!} target="_blank" rel="noopener noreferrer">
              <Ic i="i-open" class="ic s" />
              {linkName(l())}
            </a>
          )}
        </Show>
        {/* The ask it is about, past or not: what is left to do of it is there. On a page of its own its Back comes here
            again; beside the list it takes this one's place, as whatever opens there does (`switchesBeside`). */}
        <Show when={noticeAsk(notice())}>
          {(ask) => (
            <button type="button" class="btn" onClick={() => openAsk(ask(), { fromList: false })}>
              {t("asks.not.openAsk")}
            </button>
          )}
        </Show>
        {/* A past notice (dismissed, withdrawn or superseded, opened from Inbox History) is read only: nothing to dismiss. */}
        <Show when={!past()}>
          <Show when={!kept()}>
            <button type="button" class={sendsBack() || primary() || (line && !!comment.draft().trim()) ? "btn" : "btn pri"} onClick={dismiss}>
              {t("asks.w.dismiss")}
            </button>
          </Show>
          <SignOutNewDevice notice={notice()} class="btn akn-out" onDone={toInbox} />
        </Show>
        {/* About a file, so never on a plain notice. Its place is kept while the files its row says it has are still read or
            their read failed, not to be pressed: Start would have no file to name, and do nothing. */}
        <Show when={(pins()?.length ?? 0) > 0 || (delivers() && pinPending())}>
          <button type="button" class="btn" aria-busy={starting() ? "true" : undefined} disabled={starting() || pinPending()} onClick={startThread}>
            {startWords()}
          </button>
        </Show>
        <Show when={here && fromThread() && !(line && replies())}>
          <CommentButton comment={comment} />
        </Show>
      </div>
    </>
  );
  /** The title is one line, cut with an ellipsis; pressed (never on a link in it), it shows whole, as an ask's does. */
  const [whole, setWhole] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => props.id,
    () => void setWhole(false),
  );
  /** Its first line as it was written, as its row in the list has it. */
  const heading = () => parts().title || (notice() ? noticeLead(notice()!) : t("asks.notice"));
  const head = () => (
    <h1
      id={`akn-${props.id}-h`}
      class="tt who one akv-t u-trail-who"
      tabindex="-1"
      title={heading()}
      data-whole={whole() ? "" : undefined}
      onClick={(e) => {
        if (!(e.target as HTMLElement).closest("a")) setWhole((w) => !w);
      }}
    >
      {/* A title line with a link is drawn as its markdown, so the link opens from the head (as the sheet's); its plain
          words until the renderer is here. No words at all: "Notice" (`noticeLead`). */}
      <Show when={parts().titleMd} fallback={<bdi>{heading()}</bdi>}>
        {(md) => <Words text={md()} plain={parts().title} id={`akn-${props.id}-t`} class="akn-tw" />}
      </Show>
    </h1>
  );
  /** What is done with the notice besides its foot, in its title's row as an ask's is: Open thread, Copy ID, then More. */
  const ways = () => (
    <Show when={notice()}>
      <span class="akv-acts" role="group" aria-label={t("asks.not.this")}>
        <Show when={fromThread()}>
          {(x) => (
            <button type="button" class="btn ask-src" aria-label={t("asks.w.openThread")} title={t("asks.w.openThread")} onClick={() => openThread(x())}>
              <Ic i="i-open" class="ic s" />
              <span class="akv-al">{t("asks.w.openThread")}</span>
            </button>
          )}
        </Show>
        <CopyIdButton id={props.id} kind="notice" class="ib" />
        <Show when={menuItems().length > 0}>
          <span class="akn-ways">
            <Menu label={t("asks.not.actions")} trigger={<Ic i="i-more" class="u-ic" />} align="end" items={menuItems()} onSelect={onMenuSelect} />
          </span>
        </Show>
      </span>
    </Show>
  );
  return (
    <div class="main nar akv akn-focus" data-notice={props.id} data-single-expand={expanded() ? "" : undefined} data-stage={v2() && (pins()?.length ?? 0) > 0 ? "" : undefined}>
      {/* A phone's bar, whatever there is to show under it: the dock is away on a notice (shell/dock.ts), so its trail is
          the way out of one still read, or not found. */}
      <Show when={phone()}>
        <header class="pgh u-trail-h">
          <ScreenTrail shape="stacked" />
          {head()}
          {ways()}
        </header>
      </Show>
      {/* Drawn once the notice is read: its files' block says on its own when they are still read (`pinState`). */}
      <Show
        when={notice() !== undefined}
        fallback={
          <p class="nil akv-ld" role="status">
            {t("asks.w.loading")}
          </p>
        }
      >
        <Show
          when={notice()}
          fallback={
            <div class="akv-nf">
              <p class="nil">{t("asks.not.notFound")}</p>
              <p class="q">{t("asks.not.maybeDismissed")}</p>
              <button type="button" class="btn" onClick={() => climb(inbox())}>
                {t("asks.view.backInbox")}
              </button>
            </div>
          }
        >
          {(n) => (
            <>
              <Show when={!phone()}>
                <div class="akv-nav" data-trail-host>
                  {/* Beside the Inbox's list there is nothing to go up to: it closes. */}
                  <Show
                    when={!inboxBeside()}
                    fallback={
                      <>
                        <button type="button" class="ib akv-x" aria-label={t("asks.w.close")} title={t("asks.w.close")} onClick={toInbox}>
                          <Ic i="i-x" />
                        </button>
                        <Show when={v2()}>
                          <button type="button" class="ib akv-exp" aria-label={t("asks.expand")} title={t("asks.expand")} onClick={expand}>
                            <Ic i="i-full" class="ic s" />
                          </button>
                        </Show>
                      </>
                    }
                  >
                    <ScreenTrail shape="stacked" />
                    {/* Expanded from beside the list, with room for both: the way back beside it. The trail is the way out. */}
                    <Show when={besideAgain()}>
                      <SingleAskFocusBar onBeside={showBeside} />
                    </Show>
                  </Show>
                  {/* The keys, as an open ask says its own: beside the list, while they lead to another notice. */}
                  <span class="akv-end">
                    <Show when={inboxBeside() && noticeSteps(props.id)}>
                      <p class="kh q akv-kh">
                        <span>
                          <kbd>J</kbd> <kbd>K</kbd>{" "}{t("asks.view.move")}
                        </span>
                      </p>
                    </Show>
                  </span>
                </div>
              </Show>
            <article class="akv-a" aria-labelledby={`akn-${props.id}-h`}>
              <header class="akv-h akn-h">
                <Show when={!phone()}>
                  <div class="akv-tr">
                    {head()}
                    {ways()}
                  </div>
                </Show>
                {/* Where it came from and when, as an ask says who asked: its project, its thread, how many files. */}
                <div class="akv-m">
                  <Show when={delivers()}>
                    <span class="akn-chip">{t("asks.not.delivered")}</span>
                  </Show>
                  <Show when={past()}>
                    <span class="akn-chip akn-past">{t("asks.dis.dismissed")}</span>
                  </Show>
                  <Show when={originProject() || fromThread()}>
                    <p class="q akv-from ask-from">
                      <ProjectTag project={originProject()} />
                      <Show when={fromThread()}>
                        {(x) => <To to={{ project: threadPlace(), screen: { kind: "thread", id: x() } }}>{str(thread()?.title) || t("asks.w.thread")}</To>}
                      </Show>
                    </p>
                  </Show>
                  <Show when={many()}>
                    <span class="q num akv-fact">
                      <bdi>{t("asks.nFiles", { n: pins()!.length })}</bdi>
                    </span>
                  </Show>
                  <span class="q num akv-fact">
                    <bdi>
                      {/* As the sheet says it (`NoticeDetailSheet`): under a finger the moment itself, which has no tooltip to ask. */}
                      <time datetime={isoTime(at())} title={fullTime(at()) || undefined}>
                        {(finger() ? dayClock : ago)(at())}
                      </time>
                    </bdi>
                  </span>
                </div>
              </header>
              {/* What it says and what it brings: one under the other, or, expanded, beside each other (ask-stage.css). */}
              <div class="akn-b">
              <Show
                when={newDevice()}
                fallback={
                  <Show when={parts().body}>
                    {(body) => (
                      <div class="akn-words">
                        <Words text={body()} id={`akn-${props.id}-w`} class="akm" hubImages project={str(n().project) || undefined} noteTo={picturesNoteTo()} />
                      </div>
                    )}
                  </Show>
                }
              >
                {(d) => <NewDeviceCard notice={n()} device={d()} on="page" />}
              </Show>
              <NewDeviceNote notice={n()} device={newDevice()} block={kept()} past={past()} />
              <Show when={links().length > 0}>
                <section class="akn-links" aria-label={t("asks.not.links")}>
                  <For each={links()}>{(l) => <LinkCard block={l} />}</For>
                </section>
              </Show>
              <Show when={pinState() === "loading"}>
                <PinsWait label={noticePinsWords(pinsCount()).loading} focus={pins.retrying()} />
              </Show>
              <Show when={pinState() === "error"}>
                <PinsFailed label={noticePinsWords(pinsCount()).failed} onRetry={pins.retry} />
              </Show>
              <Show when={(pins()?.length ?? 0) > 0}>
                <section class={["akpin", { "akn-files": many() }]} data-tabs={tabbed() ? "" : undefined} aria-label={many() ? t("asks.not.deliveredFiles") : t("asks.not.deliveredFile")}>
                  <Show when={tabbed()}>
                    <FileTabs files={pins()!.map((p) => ({ id: p.deliverable, name: p.name, media: p.media_type }))} at={fileAt()} label={t("asks.files")} panel={filePanel} onPick={setTab} />
                  </Show>
                  <For each={pins()!.map((p) => p.deliverable)}>
                    {(id) => (
                      <Show when={pins()?.find((p) => p.deliverable === id)}>
                        {(p) => (
                          <div class="akp-slot" id={filePanel(id)} role={tabbed() ? "tabpanel" : undefined} aria-label={tabbed() ? p().name : undefined} data-away={tabbed() && fileAt() !== id ? "" : undefined}>
                          <NoticeFile
                            notice={props.id}
                            pin={p()}
                            // The first at once, and any its tab opened; the rest, out of sight in the same place, as
                            // the files come near the screen, so what waits on each is known unopened.
                            eager={looked().has(id)}
                            model={modelOf(p())}
                            head={live(p()).head_revision ?? p().head_revision ?? null}
                            placement={placementOf(id)}
                            onOpen={(pl) => (pl === "panel" ? setOpen(null) : openOver({ deliverable: id, placement: pl }))}
                            sendBack={loadedOf(id) ? sendBackThread(id) : null}
                            fromThread={fromThread()}
                            onOpenThread={fromThread() ? () => openThread(fromThread()!) : undefined}
                            onOpenInFiles={inFilesOf(id) ? () => openInFiles(inFilesOf(id)!) : undefined}
                            // Expanded, Compare and Full screen cover the head: the file's own More pins it then, to the
                            // same sidebar. In the column the head's More has it for a notice of one file, never twice;
                            // a notice of several keeps it on each file's own More.
                            sidebarPin={placementOf(id) !== "panel" || many() ? sidebarPin(id) : undefined}
                            onToggleSidebarPin={placementOf(id) !== "panel" || many() ? (pinned) => toggleSidebarPin(id, pinned) : undefined}
                            onUnpinSidebar={(placementOf(id) !== "panel" || many()) && sidebarPinRow(id) ? () => void unpinRow(sidebarPinRow(id)!) : undefined}
                            siblings={among(id)}
                            filesInBar={many()}
                            foot={placementOf(id) !== "panel" ? actions(true) : undefined}
                            trayMount={trayHere(id) ? trayMount() : null}
                            onLoaded={(l) => onLoaded(id, l)}
                            closeCheck={(c) => void (c ? checks.set(id, c) : checks.delete(id))}
                            saveCheck={(c) => void (c ? saves.set(id, c) : saves.delete(id))}
                            pendingCheck={(p) => onPending(id, p)}
                          />
                          </div>
                        )}
                      </Show>
                    )}
                  </For>
                </section>
              </Show>
              </div>
              <footer class="akn-foot">
                <div class="akn-tray" ref={(el) => setTrayMount(el)} />
                <Show when={v2()} fallback={actions(!opened())}>
                  <div class="akn-bar" ref={(el) => (footBar = el)} style={{ "min-height": opened() ? `${footHeld()}px` : undefined }}>
                    {actions(!opened(), true)}
                  </div>
                </Show>
              </footer>
              {/* Made only while asked, at the body's end: a file Expanded over the window (`PinFrame`) made what was there
                  then inert, never what comes after. */}
              <Show when={dismissing()}>
                <Portal>
                  <Confirm
                    open
                    title={t("asks.not.unsentAsk")}
                    lead={t("asks.not.unsentHow")}
                    ok={t("asks.w.dismiss")}
                    safe={t("asks.not.keep")}
                    onOk={dismissNow}
                    onCancel={keepNotice}
                  />
                </Portal>
              </Show>
            </article>
            </>
          )}
        </Show>
      </Show>
    </div>
  );
}

/**
 * One file a notice delivers, in Notice Focus's column or over the window (Expanded, Compare, Full screen): its cue and a
 * way to compare when it moved on since, then the file itself, delivered. Back from Expanded or Full screen keeps the
 * file as it is; Back from Compare runs its close steps (Office saves first) and mounts it again in the column.
 */
function NoticeFile(props: {
  /** The notice it is delivered by: a revision picked here is let go once another notice is opened. */
  notice: string;
  pin: DeliverablePinRecord;
  /** Opened at once (the notice's first file); any other waits until it comes near the screen. */
  eager: boolean;
  model: NoticePinModel;
  /** The head as the file is here (`livePinOf`): what Compare compares the delivered revision with. */
  head: string | null;
  placement: DeliverablePlacement;
  onOpen: (p: DeliverablePlacement) => void;
  /** Where what waits on the file goes: the notice's thread, else the file's own (`sendBackThreads`). */
  sendBack: string | null;
  fromThread: string | null;
  onOpenThread?: () => void;
  onOpenInFiles?: () => void;
  sidebarPin?: { pinned: boolean; disabled?: boolean } | null;
  onToggleSidebarPin?: (pinned: boolean) => void;
  onUnpinSidebar?: () => void;
  /** Several files: Open in Files on this file's own bar in the column too, as the head names no one file. */
  filesInBar: boolean;
  /** The notice's other files, while this one is open over the window. */
  siblings?: FileSiblings | null;
  foot?: JSX.Element;
  trayMount: HTMLElement | null;
  onLoaded: (l: DeliverableLoaded) => void;
  /** Hands Notice Focus this file's close steps; null once no surface of it is mounted. */
  closeCheck: (c: (() => Promise<boolean>) | null) => void;
  /** Hands Notice Focus this file's save state; null once no surface of it is mounted. */
  saveCheck: (c: DeliverableSaveCheck | null) => void;
  /** Hands Notice Focus what waits on this file, live; null once no surface of it is mounted. */
  pendingCheck: (p: DeliverablePending | null) => void;
}): JSX.Element {
  /** Bumped to mount the file again: a move that ran its close steps (Back from Compare), never Expand and back. */
  const [mount, setMount] = createSignal(0, { ownedWrite: true });
  /**
   * The revision switched to here (`Rev N ▾`, the head button, the proposal pill); null: the delivered one. Let go once the notice pins
   * another revision, or another notice is opened, so a new delivery is shown as delivered.
   */
  const [picked, setPicked] = createSignal<string | null>(null, { ownedWrite: true });
  const pinnedKey = createMemo(() => `${props.notice}|${props.pin.deliverable}|${props.pin.revision ?? ""}`);
  createEffect(pinnedKey, (_, was) => {
    if (was !== undefined) setPicked(null);
  });
  const pickRevision = (r: DeliverableRevisionRecord, opts?: { latest?: boolean }) => setPicked(opts?.latest && r.id === props.pin.revision ? null : r.id);
  /**
   * A file past the first opens once its slot comes near the screen (`useNearViewport`), as the Inbox's cards do: a
   * notice of twelve files never reads, mints and draws all twelve at once. Until then its slot keeps a file's room
   * (`.akn-file-wait`), so the slots below stay out of reach of the margin rather than all counting as near together.
   * Open over the window, it is drawn whatever its slot, and once drawn it stays: back in a slot never yet near the
   * screen, the file keeps what it loaded.
   */
  const [slot, setSlot] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const near = useNearViewport(slot);
  const drawn = createMemo<boolean>((was) => was || props.eager || props.placement !== "panel" || near());
  let check: (() => Promise<boolean>) | null = null;
  /**
   * What a mount hands up (its close steps, its save state), the newest mount's alone: an older mount going after it
   * (Back mounts the file again) never clears what the newer one handed.
   */
  const newest = <T,>(hand: (c: T | null) => void) => {
    let held: T | null = null;
    return () => {
      let mine: T | null = null;
      return (c: T | null) => {
        if (c) mine = held = c;
        else if (!mine || held !== mine) return;
        else held = null;
        hand(held);
      };
    };
  };
  const closeOf = newest<() => Promise<boolean>>((c) => {
    check = c;
    props.closeCheck(c);
  });
  let save: DeliverableSaveCheck | null = null;
  const saveOf = newest<DeliverableSaveCheck>((c) => {
    save = c;
    props.saveCheck(c);
  });
  const pendingOf = newest<DeliverablePending>((p) => props.pendingCheck(p));
  const sendBackRow = useRow("thread", () => props.sendBack);
  /** What a send says: the thread by name when it is not the one this page names. */
  const sentWords = () => {
    const to = props.sendBack;
    if (!to || to === props.fromThread) return t("asks.not.sentThread");
    const title = str(sendBackRow()?.title);
    return title ? t("asks.not.sentTo", { thread: title }) : t("asks.not.sentFileThread");
  };
  const back = () => {
    props.onOpen("panel");
    setMount((n) => n + 1);
  };
  /** Back from Expanded: the same mount, in the column again (`#59658`). */
  const collapse = () => props.onOpen("panel");
  const expanded = () => !placementCloses(surfacePlacement(), "panel");
  const escape = async () => {
    if (expanded()) return collapse();
    if (check && !(await check())) return;
    back();
  };
  /** Every file stays mounted, so a step closes nothing; from Compare it does, and mounts that file again in the column. */
  const siblings = (): FileSiblings | null => {
    const s = props.siblings;
    if (!s) return null;
    return {
      ...s,
      keeps: expanded(),
      onStep: (dir, by) => {
        const kept = expanded();
        s.onStep(dir, by);
        if (!kept) setMount((n) => n + 1);
      },
    };
  };
  // Open over the notice, the file is left with it: its close steps run first, whichever way the notice is left.
  onCleanup(guardInPlace({ open: () => props.placement !== "panel", save: () => save, check: () => check }));
  /** The placement the surface is given: a phone keeps Compare, drawn for its width, as an ask's pin does (`AskPin`). */
  const surfacePlacement = (): DeliverablePlacement => (phone() && props.placement !== "panel" && props.placement !== "compare" ? "mobile" : props.placement);
  // Gone, its checks go with it: Dismiss never waits on a file no longer drawn.
  onCleanup(() => {
    props.closeCheck(null);
    props.saveCheck(null);
  });
  return (
    <div class="akn-file" data-deliverable={props.pin.deliverable} ref={(el) => setSlot(el)}>
      <Show when={props.model.cue}>
        <p class="akp-cue is-loud" role="status">
          <span>{props.model.cue}</span>
          <Show when={props.model.compare}>
            <button type="button" class="lk" onClick={() => props.onOpen("compare")}>
              {props.model.compare}
            </button>
          </Show>
        </p>
      </Show>
      <Show
        when={drawn()}
        fallback={
          <div class="akn-file-wait">
            <CropWait />
          </div>
        }
      >
        <PinFrame placement={props.placement} onEscape={() => void escape()} unsaved={() => !expanded() && !!save && save() !== null} steps={async () => expanded() || !check || (await check())}>
          <Show when={`${props.pin.deliverable}#${mount()}`} keyed>
            {(_key) => {
              const close = closeOf();
              const saveHere = saveOf();
              const pendingHere = pendingOf();
              return (
                <DeliverableView
                  target={{ kind: "deliverable", id: props.pin.deliverable, compare: props.placement === "compare" ? (props.pin.revision ?? null) : null }}
                  rev={props.placement === "compare" ? props.head : (picked() ?? props.pin.revision ?? null)}
                  // Version history (`Rev N ▾`) on a notice too: the file shows the revision picked in place.
                  onPickRevision={pickRevision}
                  pin={props.pin}
                  // The bar keeps Delivered Expanded and in Compare too (11.5).
                  delivered
                  context="notice"
                  // What waits here goes back to the thread the notice came from, where the record takes it.
                  thread={props.sendBack ?? undefined}
                  placement={surfacePlacement()}
                  onPlacementChange={(pl) => {
                    const from = surfacePlacement();
                    props.onOpen(pl === "compare" ? "compare" : pl === "fullpage" ? "fullpage" : "panel");
                    // Only a move that ran the surface's close steps mounts it again, as Back from Compare does.
                    if (placementCloses(from, pl)) setMount((n) => n + 1);
                  }}
                  // In the column again: the same mount from Expanded, mounted again from Compare (its close steps run first).
                  onClose={props.placement !== "panel" ? () => (expanded() ? collapse() : back()) : undefined}
                  closeKeeps={expanded()}
                  siblings={siblings()}
                  nameHint={props.pin.name}
                  closeCheck={close}
                  saveCheck={saveHere}
                  pendingCheck={pendingHere}
                  onOpenThread={props.onOpenThread}
                  onOpenInFiles={props.onOpenInFiles}
                  filesInBar={props.filesInBar}
                  sidebarPin={props.sidebarPin}
                  onToggleSidebarPin={props.onToggleSidebarPin}
                  onUnpinSidebar={props.onUnpinSidebar}
                  foot={props.foot}
                  trayMount={props.trayMount}
                  onLoaded={props.onLoaded}
                  onSaid={(w) => toast(w === t("asks.not.sentThread") ? sentWords() : w)}
                />
              );
            }}
          </Show>
        </PinFrame>
      </Show>
    </div>
  );
}

/**
 * A notice's files in the Inbox's list (11.5, 11.1): the thread's own card shell, its first file's name, `Rev 6,
 * delivered` (or `+N more` when it delivers several), then that file cropped at the delivered revision. One target: it
 * opens Notice Focus, where every file is drawn. It takes the place of the retired row and its drawer: nothing opens over
 * the list.
 */
export function NoticeCard(props: { notice: string; project: string | null }): JSX.Element {
  const row = useRow("notice", () => props.notice);
  const pins = usePins(() => props.notice, true, undefined, () => row()?.rev);
  const [loaded, setLoaded] = createSignal<DeliverableLoaded | null>(null, { ownedWrite: true });
  // The file opens once its crop comes near the screen: a list of video notices never mints and fetches them all at once.
  const [crop, setCrop] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  // In low-bandwidth mode there is no crop, and the card itself says so.
  const [card, setCard] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const open = () => go({ project: props.project, screen: { kind: "needs", notice: props.notice } });
  const pin = () => pins()?.[0] ?? null;
  // In low-bandwidth mode the file is not read to crop it (a release is live, and stays): its head alone, one row that opens
  // the notice, from what the hub says of the file. Decided once.
  const spares = decideLowBandwidth();
  const spared = () => spares() === true && !isReleaseDeliverable(pin());
  const near = useNearViewport(() => (spared() ? card() : crop()));
  const [said, setSaid] = createSignal<{ deliverable: DeliverableRecord; revisions: readonly DeliverableRevisionRecord[] } | null>(null, { ownedWrite: true });
  createEffect(
    () => {
      const p = spared() && near() ? pin() : null;
      return p && (!isPullRequestDeliverable(p) || prCardHidden()) ? `${p.deliverable}|${p.revision ?? ""}|${link()}` : "";
    },
    (key) => {
      if (!key) return;
      const [id = "", rev = ""] = key.split("|");
      let gone = false;
      const read = async () => {
        const d = await getDeliverable(id);
        const known = [...(d.head ? [d.head] : []), ...(d.proposed ?? [])];
        // One delivered before the newest is in the file's history alone.
        const older = rev && !known.some((r) => r.id === rev) ? await listRevisions(id).catch(() => null) : null;
        if (!gone) setSaid({ deliverable: d.deliverable, revisions: [...known, ...(older?.revisions ?? [])] });
      };
      void read().catch(() => undefined);
      return () => void (gone = true);
    },
  );
  /** What reading the file delivered would take, once the hub has said it. */
  const spareSize = () => {
    const p = spared() ? pin() : null;
    const d = said();
    const r = p && d ? d.revisions.find((x) => x.id === (p.revision ?? d.deliverable.head_revision)) : null;
    const bytes = Number(r?.byte_size) || 0;
    return bytes ? sizeWords(bytes) : "";
  };
  const more = () => Math.max(0, (pins()?.length ?? 0) - 1);
  const word = () => {
    const p = pin();
    if (!p) return "";
    if (more() > 0) return t("asks.nMore", { n: more() });
    const seq = p.revision ? (loaded() ?? said())?.revisions.find((r) => r.id === p.revision)?.seq : undefined;
    return noticePinModel({ pin: p, pinnedSeq: seq }).cardWord;
  };
  // A release (NI-P2, an app build) is live in its card: its QR code, Install and Copy share link are pressed here, and
  // the card already says the app's name and build, so the head says only what it is and that it was delivered.
  const release = () => isReleaseDeliverable(pin());
  /** A cloud provider's product (`Google Sheets`), said in the head as quiet metadata once the file is read. */
  const providerName = () => {
    const d = (loaded() ?? said())?.deliverable;
    return d && !release() ? providerNameOf(d) : null;
  };
  /** What the head says of the file, after its mark. */
  const headWords = (p: Accessor<DeliverablePinRecord>) => (
    <>
      <span class="dlc-name">{release() ? releaseCardWord(loaded()?.deliverable ?? {}) : p().name}</span>
      <Show when={providerName()}>{(name) => <span class="dlc-prov dlv-prov-badge">{name()}</span>}</Show>
      <span class="dlc-rev">{word()}</span>
      <Show when={spareSize()}>
        {(size) => (
          <span class="dlc-rev dlc-size num">
            <bdi dir="ltr">{size()}</bdi>
          </span>
        )}
      </Show>
    </>
  );
  return (
    <Show when={pin()}>
      {(p) => (
        // A pull request (NI-W2) is live in its own card: its Refresh and Open on its forge are pressed in place. On a
        // hub that does not offer that card it is a file as any other.
        <Show
          when={!isPullRequestDeliverable(p()) || prCardHidden()}
          fallback={<PrLiveCard class="akn-card" deliverable={p().deliverable} rev={p().revision ?? null} word={prCardWord(p())} status={word()} onOpen={open} onLoaded={setLoaded} />}
        >
          <article class="ue-card dlc akn-card" data-release={release() ? "true" : undefined} data-compact={spared() ? "true" : undefined} data-spared={spared() ? "" : undefined} onClick={() => spared() && open()} ref={(el) => setCard(el)}>
            <header class="dlc-head">
              <Show when={spared()}>
                <Ic i={glyphFor(p().name, said()?.deliverable.media_type, said()?.deliverable.source)} class="ic s dlc-ic" />
              </Show>
              {/* In low-bandwidth mode its words are one box, so a phone sets the name over its facts (`.dlc-t`). */}
              <Show when={spared()} fallback={headWords(p)}>
                <span class="dlc-t">{headWords(p)}</span>
              </Show>
              <button type="button" class="btn dlc-act" onClick={(e: MouseEvent) => (e.stopPropagation(), open())}>
                {t("asks.w.open")}
              </button>
            </header>
            <Show when={!spared()}>
              <div class={["dlc-crop", { "dlc-live": release() }]} aria-hidden={release() ? undefined : "true"} onClick={() => !release() && open()} ref={(el) => setCrop(el)}>
                <div class="dlc-crop-in" inert={!release()}>
                  <Show when={near() && (release() || spares() !== null)} fallback={<CropWait />}>
                    <DeliverableView target={{ kind: "deliverable", id: p().deliverable }} rev={p().revision ?? null} placement="inline" onLoaded={setLoaded} />
                  </Show>
                </div>
              </div>
            </Show>
          </article>
        </Show>
      )}
    </Show>
  );
}
