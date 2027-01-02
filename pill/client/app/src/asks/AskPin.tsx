// An ask that pins revisions (DELIVERABLES_UNIFIED_SPEC 11.4): one block between the ask's facts and its question, one
// file after another when it pins several. Each file is the Deliverable Surface itself in the ask's column, with Pinned
// in its bar while the pinned revision is in view; notes, replies and light edits work in place. Over the files, a cue
// when there is something to say; under them, the answers, which say what they carry: Approve, Approve with my edits
// (N), and while a file has changed under its pin, Compare rev X with rev Y first, then Approve rev Y; Request changes.
// Once the member has notes waiting (on the files, or elsewhere on the ask), Send notes (N) comes first and the step
// forward second. There is never a greyed Approve. Compare opens over the window, and its foot is the ask's answer bar in
// one line.
//
// What was written on the files here goes with the answer, never on its own: the replies that wait, then the drafts and
// the revision the member approved (`deliverable.answer_review`). The ask's screen sends it (`carry`) only once the
// answer itself is ready to go, so an answer that stops short (a question left empty, a file still uploading) sends
// nothing. That holds for an ask of several questions too, whose own bar answers it. Before it goes, every pinned file's
// save is let land (what is staged saved, a save under way waited for a bounded while). The held edits go only once
// every save is done: still unsaved, in conflict or saving after that, the answer goes without them and they wait in
// the file's tray, as Notice Focus's Start thread does.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import { hasFeature } from "../features";
import { FileTabs } from "./FileTabs";
import { expandedFile } from "./askExpand";
import { lineReady, link, status } from "../sync";
import { phone } from "../route";
import { toast } from "../kit/Toast";
import { listAllNotes, onDeliverableChanged, readPins, sendDeliverableCommand } from "../deliverables/hubBridge";
import { DeliverableView, type DeliverableLoaded } from "../deliverables/DeliverableView";
import { queuedReplies, repliesGoing, repliesNamedSince, repliesToSend, takeBatchReplies } from "../deliverables/replyQueue";
import { askGoneReplies, dropGoneReplies } from "../deliverables/goneReplies";
import { readStartFacts } from "../deliverables/readStartFacts";
import { OWN_DRAFTS_MOST, ownDrafts } from "../deliverables/startFacts";
import type { DeliverablePlacement } from "../deliverables/adapterContract";
import { placementCloses } from "../deliverables/surfaceModel";
import { guardInPlace } from "../deliverables/inPlaceLeave";
import { stepHold, type FileSiblings, type StepBy, type StepDir } from "../deliverables/FileSteps";
import type { Actor, DeliverablePinRecord, DeliverableRevisionRecord, NoteBatchReplyArgs } from "../deliverables/types";
import type { DeliverableSaveCheck } from "../deliverables/DeliverableSurface";
import { PINS_SLOW_MS, SETTLE_PINS_MS, approvalCheck, askPinModel, askPinsWords, carryPlan, livePinOf, pinCarries, pinDraftIds, pinsHoldAnswers, pinsShown, pinsUnsaved, samePin, settlePins, type AskPinModel } from "./askPin";
import { letFocusGo, PinFrame } from "./PinFrame";
import { heldNow, heldOf, hold } from "./held";
import { commentHeld } from "./commentFold";
import { moved } from "./focusQueue";
import { forgetRequest, recallRequest, rememberRequest, shouldPromptForChanges, type RequestComposerProps } from "./requestChanges";
import { PinsFailed, PinsWait } from "./PinsWait";
import { hubMap } from "../shell/hubMap";
import { afterHandOver } from "../kit/handoff";
import { useParked, whileShown } from "../thread/parked";
import { keepPins, pinsKeyOf, warmPins } from "./askWarm";
import type { Ahead } from "./sendRow";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

/**
 * Pins compared from their ask, at the head compared (`<ask>|<deliverable>|<head>`): Approve then names the revision
 * compared (kept while the app is open). A head past it is compared again, never taken as seen.
 */
const compared = new Set<string>();
/** Back to the tab: at most one read of the pins in this long (visible and focused arrive together). */
const REFRESH_GAP_MS = 1000;
const comparedKey = (ask: string, deliverable: string, head: string | null | undefined) => `${ask}|${deliverable}|${head ?? ""}`;

/**
 * How an answer's carry ended (`onCarry`): true, the answer may go; false, it was refused or held back (a toast says why,
 * or Compare opened); `prompted`, What changes? opened first. Only true sends the answer, and only false is a refusal.
 */
export type CarryEnd = boolean | "prompted";

/**
 * What an answer carries, as the ask's screen runs it (`onCarry`). `run`: all of it, waited for before the answer goes.
 * `clean`: for an answer that carries nothing the member wrote or changed on the files and that names the revision they
 * looked at: what is left to do ahead of it (the pins read again, for a yes), to run behind the screen, which moves on at
 * once (`answerBehind`); null when there is anything to carry, or to wait for, or to look at first: `run` it is.
 */
export interface AnswerCarry {
  run: (verdict: "yes" | "no" | null) => Promise<CarryEnd>;
  clean: (verdict: "yes" | "no" | null) => Ahead | null;
}

/** The asks whose yes was stopped behind the screen by a file someone else changed: Compare opens as they come back. */
const compareNext = hubMap<string>();
/** Whether `ask` opens in Compare as it comes back, which covers its bar. */
export const comparesNext = (ask: string): boolean => compareNext.get(ask) !== undefined;

export function AskPin(props: {
  ask: string;
  /**
   * The ask's own row revision, for a row an older hub wrote (no `pinnedCount`): a pin made again on it (V2 pinned over
   * V1) moves it, and the pins are read again at once, never only on a reload. A row that counts its pins says so itself
   * (`pinsRev`).
   */
  askRev?: number | string;
  /** The ask can be answered here and now: the answers are drawn. */
  answerable: boolean;
  /** Its one question asked a yes or a no: the pin's answers stand in for the answer bar's. */
  verdict: boolean;
  busy?: boolean;
  onAnswer: (e: MouseEvent, verdict: "yes" | "no") => void;
  /** Whether the ask pins anything: its host hides its own answer bar when it does. */
  onPinned?: (pinned: boolean) => void;
  /**
   * Hands the ask's screen what an answer carries: run it once the answer is ready to go, before it is sent. It
   * resolves how that ended (`CarryEnd`); the answer is sent only on true.
   */
  onCarry?: (carry: AnswerCarry | null) => void;
  /** The member's notes elsewhere on the ask that go with the answer (a page's, Review's): counted in Send notes (N). */
  extraNotes?: number;
  /** Hands the ask's screen how many notes and replies wait on the pinned files, for its own answer bar. */
  onNotesCount?: (n: number) => void;
  /**
   * The one question the pin's answers stand in for: Request changes then asks what to change first (`.akp-req`), the
   * words held on this part (`held.ts`) and sent with the no. Left out, Request changes sends the no at once.
   */
  part?: string;
  /** The ask's thread and project, for the mic in What changes? (`VoiceButton`). */
  thread?: string | null;
  project?: string | null;
  /** Why the hub refused the answer, said under What changes? while it is open. */
  why?: string;
  /**
   * Draws What changes? (`RequestComposer`, Questions.tsx), handed in by the ask's screen so the pin itself carries no
   * mic or answer bar code. Left out (with `part`), Request changes sends the no at once.
   */
  composer?: (p: RequestComposerProps) => JSX.Element;
  /** The page's foot, once drawn: its answers stand there, where every ask's are, never under the file. */
  foot?: HTMLElement | null;
  /**
   * How many files the ask pins, as its synced row says (`pinsExpected`): over 0, their place is drawn at once while
   * they are read; 0, nothing is; undefined (an older hub, or nothing pinned), only once the read is slow.
   */
  pinnedCount?: number;
  /** The revision of the ask's last pin (`pins_rev`): when it moves, the pins are read again, those shown kept meanwhile. */
  pinsRev?: number;
}): JSX.Element {
  /** The ask is drawn ahead of being opened, out of sight (`AskPanes.tsx`): its files' list is read, no file is drawn yet. */
  const parked = useParked();
  const [opened, setOpened] = createSignal(!untrack(parked), { ownedWrite: true });
  // Handed on to from an answer, its words and answers come first: the files are drawn once those have been painted.
  createEffect(parked, (away) => (away || untrack(opened) ? undefined : afterHandOver(() => setOpened(true))));
  // What was read ahead of opening it (`askWarm.ts`), drawn on the first frame and read again behind it.
  const ahead = untrack(() => warmPins(props.ask, pinsKeyOf(props.pinnedCount, props.pinsRev, props.askRev)));
  const [pins, setPins] = createSignal<readonly DeliverablePinRecord[]>(ahead?.deliverables ?? [], { ownedWrite: true });
  const [loaded, setLoaded] = createSignal<ReadonlyMap<string, DeliverableLoaded>>(new Map(), { ownedWrite: true });
  const [seen, setSeen] = createSignal<ReadonlySet<string>>(new Set([...compared].filter((k) => k.startsWith(`${props.ask}|`))), { ownedWrite: true });
  /** The pin open over the window (Expanded or Compare), by deliverable, and how. */
  const [open, setOpen] = createSignal<{ deliverable: string; placement: DeliverablePlacement } | null>(null, { ownedWrite: true });
  /** Bumped when a pinned file's head moves here (a save): the pins are read again in the background. */
  const [again, setAgain] = createSignal(0, { ownedWrite: true });
  /** Each pinned file's head as last read, to know when it moved. */
  const heads = new Map<string, string | null>();
  /** Each pinned file's save state as its surface reads it (`saveCheck`), by deliverable: gone with its surface. */
  const saves = new Map<string, DeliverableSaveCheck>();
  /** Answers waiting for a pinned file's view to tell the head a save made (`newHead`): each ends once it does. */
  const headWaits = new Set<{ id: string; before: string | null; done: () => void }>();
  onCleanup(() => {
    for (const w of [...headWaits]) w.done();
  });
  /** Waits, at most `ms`, for the file's view to tell a head other than `before` (`onLoaded`). */
  const newHead = (id: string, before: string | null, ms: number) =>
    new Promise<void>((resolve) => {
      if (ms <= 0) return resolve();
      let timer: ReturnType<typeof setTimeout> | undefined;
      const w = {
        id,
        before,
        done: () => {
          clearTimeout(timer);
          headWaits.delete(w);
          resolve();
        },
      };
      timer = setTimeout(w.done, ms);
      headWaits.add(w);
    });
  /**
   * Whether a file whose save was not done at the press, and is now, is still to tell the head that save made: its view
   * reads the file again after a save, and may say so only after the save resolved (a slow line). Not when its surface
   * says the save made no revision, or the one already shown.
   */
  const awaitsHead = (id: string, before: string | null) => {
    const check = saves.get(id);
    if (!check || check() !== null) return false;
    if ((loaded().get(id)?.head?.id ?? null) !== before) return false;
    if (!check.savedVersion) return true;
    const made = check.savedVersion();
    return made !== undefined && made !== before;
  };
  /**
   * The newest read of the pins asked for: an older one that lands after it (a previous ask's, a read from before a
   * save) is dropped, never laid over what the newer one said.
   */
  let pinsAsked = 0;
  /** The pins as read, the very same list kept while nothing in it changed (nothing drawn again). */
  const takePins = (all: readonly DeliverablePinRecord[]) =>
    setPins((was) => (was.length === all.length && was.every((p, i) => samePin(p, all[i]!)) ? was : all));
  /**
   * The ask whose pins were read at least once. A read again that fails (offline, the line dropped on a tab switch)
   * keeps what that read said: the ask's screen never draws its own answer bar under the pinned file's meanwhile.
   */
  let readFor: string | null = ahead ? untrack(() => props.ask) : null;
  /**
   * A read of the pins is under way; the newest one failed with none read for this ask; it outlasted `PINS_SLOW_MS`.
   * Under way from the start (the read below runs on mount), so a count already synced draws the place on frame 0.
   */
  const [reading, setReading] = createSignal(true, { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [slow, setSlow] = createSignal(false, { ownedWrite: true });
  /** Bumped by Try again; `retrying` while the read it asked for runs (its place drawn at once, and focused). */
  const [retried, setRetried] = createSignal(0, { ownedWrite: true });
  const [retrying, setRetrying] = createSignal(false, { ownedWrite: true });
  const retry = () => {
    setRetrying(true);
    setRetried((n) => n + 1);
  };
  /**
   * The ask's pin facts as one key, through a memo: the read runs again when the count or `pins_rev` moves (a pin made
   * again, V2 over V1, moves it too), never on another write of the ask's row (an answer, an update), as `useRow` keys
   * its own reads. A row with no count (an older hub's) has no `pins_rev` either: its own revision then says a pin
   * moved. An effect that read `askRev` itself would read the pins again on every write of the row, moved or not.
   */
  const pinsKey = createMemo(() => pinsKeyOf(props.pinnedCount, props.pinsRev, props.askRev));
  // Read on the ask, the line, a save here, Try again, and a pin that lands while the ask is open (`pins_rev`, pushed by
  // sync with the ask's row): the files shown stay while they are read again, never swapped back to their place.
  createEffect(
    () => [props.ask, link(), again(), pinsKey(), retried()] as const,
    ([ask, , , key]) => {
      const asked = ++pinsAsked;
      // Another ask's files are never shown under this one while its own are read.
      if (readFor !== null && readFor !== ask) {
        readFor = null;
        setPins([]);
      }
      setReading(true);
      setFailed(false);
      // After Try again the place is drawn at once, count known or not.
      setSlow(untrack(retrying));
      const timer = setTimeout(() => asked === pinsAsked && setSlow(true), PINS_SLOW_MS);
      void readPins({ ask }).then(
        (r) => {
          if (asked !== pinsAsked) return;
          clearTimeout(timer);
          readFor = ask;
          takePins(r.deliverables ?? []);
          keepPins(ask, key, r);
          setReading(false);
          setRetrying(false);
        },
        () => {
          if (asked !== pinsAsked) return;
          clearTimeout(timer);
          setReading(false);
          setRetrying(false);
          if (readFor !== ask) setFailed(true);
        },
      );
      return () => clearTimeout(timer);
    },
  );
  /** What the block shows (`pinsShown`): the files, their place while read, the read failed, or nothing. */
  const shown = createMemo(() => pinsShown({ files: pins().length > 0, reading: reading(), failed: failed(), slow: slow(), expected: props.pinnedCount }));
  // The ask's screen hides its own answer bar while the ask pins files (`pinsHoldAnswers`): from the first frame when
  // their count is known (their answers come with them), never its bar drawn and then taken away; and while a read of
  // files known to be there failed, so no yes goes without them in view (Try again is the way on). Not known to be
  // there and failed: the ask's own bar, as before.
  createEffect(
    () => pinsHoldAnswers(shown(), props.pinnedCount),
    (any) => {
      props.onPinned?.(any);
    },
  );
  // Back to this tab (another may have saved meanwhile): the pins are read again at once, not only once sync says so.
  // Visible and focused arrive together on a tab switch: one read for both.
  if (typeof document !== "undefined") {
    let refreshedAt = 0;
    const refresh = () => {
      if (document.visibilityState !== "visible" || Date.now() - refreshedAt < REFRESH_GAP_MS) return;
      refreshedAt = Date.now();
      setAgain((n) => n + 1);
    };
    whileShown(useParked(), () => {
      document.addEventListener("visibilitychange", refresh);
      window.addEventListener("focus", refresh);
      return () => {
        document.removeEventListener("visibilitychange", refresh);
        window.removeEventListener("focus", refresh);
      };
    });
  }
  // A pinned file changed anywhere in the app (a note, a reply, a commit, a proposal answered): the pins are read again,
  // so the answers and the bar's head button speak for the file as it is now (`deliverableBus.ts`). Keyed on the files' ids, so
  // a read again that keeps the same files keeps the same listeners.
  const pinnedIds = createMemo(() => pins().map((p) => p.deliverable).join("\u0000"));
  createEffect(pinnedIds, (ids) => {
    if (!ids) return;
    const stops = ids.split("\u0000").map((id) => onDeliverableChanged(id, () => setAgain((n) => n + 1)));
    return () => stops.forEach((stop) => stop());
  });
  /**
   * The revision each pinned file is switched to here (`Rev N ▾`, the bar's head button or proposal pill), by deliverable: the pinned one when
   * none. Let go once the pin itself names another revision (pinned again), so a new pin is shown as pinned.
   */
  const [picked, setPicked] = createSignal<ReadonlyMap<string, string>>(new Map(), { ownedWrite: true });
  const pinnedRevs = createMemo(() => pins().map((p) => `${p.deliverable}=${p.revision ?? ""}`).join("\u0000"));
  createEffect(pinnedRevs, (_, was) => {
    if (was !== undefined) setPicked(new Map());
  });
  // Keyed on a memo (`engineering/solid-2-ui-hazards` §1): another ask lets go of every pick.
  const askKey = createMemo(() => props.ask);
  createEffect(
    askKey,
    (_, was) => {
      if (was !== undefined) setPicked(new Map());
    },
  );
  const pickRev = (deliverable: string, r: DeliverableRevisionRecord | null) =>
    setPicked((m) => {
      const next = new Map(m);
      if (r) next.set(deliverable, r.id);
      else next.delete(deliverable);
      return next;
    });
  const me = (): Actor | null => {
    const m = status()?.member;
    return m ? { kind: "member", member: m } : null;
  };
  /**
   * The member's own drafts on each pinned file not loaded yet, read from the hub (every page of them, as the file's
   * view and the answer read them): Send notes (N) counts them before the file's view tells its own, as the answer
   * carries them already (`pinCarries`). A file loaded is never read again here, and one finishing its load never reads
   * the others (`untrack`). The newest read asked for wins (`draftsAsked`); another ask starts from none.
   */
  const [preloadedDrafts, setPreloadedDrafts] = createSignal<ReadonlyMap<string, readonly string[]>>(new Map(), { ownedWrite: true });
  let draftsAsked = 0;
  let draftsFor: string | null = null;
  createEffect(
    () => [props.ask, link(), again(), pins()] as const,
    ([ask, , , list]) => {
      const asked = ++draftsAsked;
      if (draftsFor !== ask) {
        draftsFor = ask;
        setPreloadedDrafts(new Map());
      }
      void pinDraftIds(
        list.map((p) => p.deliverable),
        (id) => untrack(() => loaded().get(id)),
        (id) => listAllNotes(id, { batch_state: "draft", limit: OWN_DRAFTS_MOST }).then((r) => ownDrafts(r.notes ?? [], me()).map((n) => n.id)),
      ).then((got) => {
        if (asked !== draftsAsked || !got.size) return;
        setPreloadedDrafts((was) => new Map([...was, ...got]));
      });
    },
  );
  const seqOf = (p: DeliverablePinRecord, id: string | undefined) => (id ? loaded().get(p.deliverable)?.revisions.find((r) => r.id === id)?.seq : undefined);
  /** Once the file's view tells its drafts (`onLoaded`), they are the ones, none too; before, the hub's. */
  const draftsOn = (p: DeliverablePinRecord) => loaded().get(p.deliverable)?.draftIds ?? preloadedDrafts().get(p.deliverable) ?? [];
  /** What an answer takes from the file: those drafts, and the replies that go with them (`repliesToSend`). */
  const notesOn = (p: DeliverablePinRecord) => draftsOn(p).length + repliesToSend(p.deliverable, draftsOn(p));
  /**
   * The answers speak for the file as it is here (`livePinOf`): an edit saved in the pin turns Approve into Approve with
   * my edits (N) at once, never only after the pins are read again.
   */
  const modelOf = (p: DeliverablePinRecord, notes = notesOn(p)) => {
    const live = livePinOf(p, loaded().get(p.deliverable), me());
    return askPinModel({ pin: live.pin, me: me(), pinnedSeq: seqOf(p, p.revision), headSeq: seqOf(p, live.pin.head_revision), edits: live.edits, notes, compared: seen().has(comparedKey(props.ask, p.deliverable, live.pin.head_revision)) });
  };
  /** The head a pin's file is at here (`livePinOf`), else its pinned revision. */
  const headOf = (p: DeliverablePinRecord) => livePinOf(p, loaded().get(p.deliverable), me()).pin.head_revision ?? p.revision ?? null;
  /** The pin the answers speak for, of `list`: the first whose file changed under it, else the first edited, else the first. */
  const leadOf = (list: readonly DeliverablePinRecord[]) => {
    const all = list.map((p) => ({ pin: p, model: modelOf(p) }));
    return all.find((x) => x.model.state === "stale") ?? all.find((x) => x.model.state === "edited") ?? all[0] ?? null;
  };
  const lead = createMemo(() => leadOf(pins()));
  /** Notes and replies waiting on every pinned file. */
  const pinNotes = createMemo(() => pins().reduce((n, p) => n + notesOn(p), 0));
  createEffect(
    () => pinNotes(),
    (n) => {
      props.onNotesCount?.(n);
    },
  );
  // Gone, its files' notes go with it: the ask's screen counts none of them.
  onCleanup(() => props.onNotesCount?.(0));
  /** The answers' words: the lead's, with every note that goes with the answer counted (Send notes (N) first). */
  const model = createMemo((): AskPinModel | null => {
    const l = lead();
    return l ? modelOf(l.pin, pinNotes() + Math.max(0, props.extraNotes ?? 0)) : null;
  });

  /** Opens Compare on a pinned file from its ask: Approve then names the head compared. */
  const compare = (p: DeliverablePinRecord) => {
    const k = comparedKey(props.ask, p.deliverable, livePinOf(p, loaded().get(p.deliverable), me()).pin.head_revision);
    compared.add(k);
    setSeen((s) => new Set([...s, k]));
    setOpen({ deliverable: p.deliverable, placement: "compare" });
  };

  /**
   * A yes, checked against the hub before it goes: the pins are read again, and when any file moved past the
   * head this tab showed (another tab saved, someone else moved it), or the lead changed under its pin and is not
   * compared at that head, nothing is sent. The answers are redrawn from the pins read (Approve with my edits (N),
   * Compare rev X with rev Y), Compare opened when it is the step, and the member answers again. A read that fails
   * (offline) holds the yes too, said in a toast: queued, it would approve whatever head the hub has once back.
   */
  const confirmYes = async (): Promise<boolean> => {
    const shown = new Map(pins().map((p) => [p.deliverable, headOf(p)] as const));
    const asked = ++pinsAsked;
    let fresh: readonly DeliverablePinRecord[];
    try {
      fresh = (await readPins({ ask: props.ask })).deliverables ?? [];
    } catch {
      toast({ text: t("asks.pin.couldntCheck"), tone: "neutral", icon: "i-warn" });
      return false;
    }
    // The newest read: it settles the block's own (`reading`), which it took the place of.
    if (asked === pinsAsked) {
      takePins(fresh);
      setReading(false);
    }
    const l = leadOf(fresh);
    const hold = approvalCheck({ shown, fresh: fresh.map((p) => ({ deliverable: p.deliverable, head: headOf(p) })), lead: l ? { deliverable: l.pin.deliverable, model: l.model } : null });
    if (!hold) return true;
    const p = fresh.find((x) => x.deliverable === hold.deliverable);
    if (hold.compare && p) compare(p);
    else toast({ text: t("asks.pin.changed"), tone: "neutral", icon: "i-warn" });
    return false;
  };

  /** What the answer carries (see the head): replies first, then the drafts and the revision approved, in one review. */
  const carry = async (verdict: "yes" | "no" | null): Promise<CarryEnd> => {
    const noted = totalNotes() > 0;
    try {
      // Every pinned file's save lands first (see the head), and its view tells the head that save made, so the yes is
      // checked against that head and the answer carries its edits. One budget for both waits. Inside the try, so a
      // throw is the carry's refusal (a toast, false) and never leaves the ask's screen busy.
      const deadline = Date.now() + SETTLE_PINS_MS;
      const ids = pins().map((p) => p.deliverable);
      const before = new Map(ids.map((id) => [id, loaded().get(id)?.head?.id ?? null] as const));
      const dirty = ids.filter((id) => !!saves.get(id)?.());
      const settled = await settlePins(
        ids.map((id) => saves.get(id)),
        Math.max(0, deadline - Date.now()),
      );
      flush();
      await Promise.all(dirty.filter((id) => awaitsHead(id, before.get(id) ?? null)).map((id) => newHead(id, before.get(id) ?? null, deadline - Date.now())));
      flush();
      if (verdict === "yes" && pins().length > 0 && !(await confirmYes())) return false;
      // The replies of every file go together, and each file's facts are read meanwhile (one not loaded yet, its bytes
      // still minting, its machine away, read from the hub first, so the drafts and held edits are never dropped:
      // `itm_01MA6PWSN5KW9E1S3N1RWZ67M7`): one wait for all of it, never one round trip after another. The review goes
      // once every reply is taken, so it never reaches the hub before them.
      // The replies that wait go IN the review (`replies`), with the drafts and the revision approved: one event, one
      // wake, a resolved note reopened by its reply in that same event. A hub that predates them takes each reply on
      // its own first (`holdCompat.ts::sendRepliesAware`), so the review still never reaches it before them.
      // Meanwhile the replies on drafts discarded elsewhere leave the queue: the hub refuses the whole answer for one.
      // Asked here once for every file, loaded or not, so a file's own read below never asks again.
      const named = pins().map((p) => [p.deliverable, repliesNamedSince(p.deliverable)] as const);
      const askedAt = notesAt();
      const checked = Promise.all(pins().map(async (p) => [p.deliverable, await dropGoneReplies(p.deliverable)] as const));
      const files = await pinCarries(
        pins().map((p) => p.deliverable),
        (id) => loaded().get(id),
        (id) => readStartFacts(id, undefined, false),
      );
      const stillDrafts = new Map(await checked);
      // Taken for this answer (`takeBatchReplies`): a Send of the same file meanwhile never carries them too. Let go in
      // a `finally` (#36396 m-B): a throw anywhere after the take (the plan, the read of what is unsaved, the send)
      // never leaves them on their way for ever; only the hub taking the answer sends them.
      const replies = pins().map((p) => takeBatchReplies(p.deliverable));
      // One on a note still a draft (its Send was refused) waits until the note has gone, as in the file's own Send
      // (`DeliverableSurface`): the hub reads the replies before the drafts, and refuses the whole answer for it.
      // So does one on a draft the hub named during the reads above, which asked about it under no name.
      for (const r of replies) for (const note of [...(files.get(r.deliverable)?.draftIds ?? []), ...(stillDrafts.get(r.deliverable) ?? [])]) r.keep?.(note);
      for (const [id, since] of named) for (const note of since()) replies.find((r) => r.deliverable === id)?.keep?.(note);
      const allReplies: NoteBatchReplyArgs[] = replies.flatMap((r) => r.replies);
      let answered = false;
      try {
        const l = lead();
        const m = model();
        const plan = carryPlan({
          verdict,
          // The revision approved is the head as it is here: the hub's newer one when it said so first (`livePinOf`). Never
          // the head of a pre-load read (`pinCarries`): that read carries the drafts and held edits only, so a yes approves
          // what the pin showed and `confirmYes` checked, not a revision committed since.
          lead: l && m ? { model: m, head: livePinOf(l.pin, loaded().get(l.pin.deliverable), me()).pin.head_revision ?? loaded().get(l.pin.deliverable)?.head?.id ?? l.pin.head_revision ?? null } : null,
          draftIds: pins().flatMap((p) => [...(files.get(p.deliverable)?.draftIds ?? [])]),
        });
        // The member's held edits on the pinned files go with the answer whatever its verdict (`return_edits`): the ask's
        // thread is told of them and the notes in one wake per file, and the hub keeps them returned. Asked for per ask,
        // not per file: only while some pinned file offers edits here. An ask whose files' edits were all dismissed on this
        // device never announces them; one where any file still offers some asks for every pinned file's held edits, a
        // dismissed one's too (the hub returns per ask). A dismissed run comes back
        // whole once a newer save lands, when it extends the same run (another's commit in between ends it, `held_edits`).
        // Per ask too: while any pinned file's save is not done, none are asked for. Read again now as well, as an edit
        // may have come in while the answer waited.
        const unsaved = settled ?? pinsUnsaved(pins().map((p) => saves.get(p.deliverable)));
        const held = !unsaved && pins().some((p) => !!files.get(p.deliverable)?.edits);
        const carries = !!plan || held || allReplies.length > 0;
        // Send notes pressed for replies that are gone or stay back alone: with nothing left to say, it asks what to
        // change first, as `press` does with no notes, never a no that says nothing.
        if (verdict === "no" && noted && !carries && props.part !== undefined && prompts() && shouldPromptForChanges({ notes: Math.max(0, props.extraNotes ?? 0), hasComment: commentHeld(heldOf(props.ask, props.part)), composerOpen: requesting() })) {
          for (const r of replies) r.done(false);
          openRequest(askedAt);
          return "prompted";
        }
        if (carries) {
          await sendDeliverableCommand("deliverable.answer_review", { ask: props.ask, ...(plan ?? { attached_note_ids: [] }), ...(held ? { return_edits: true } : {}), ...(allReplies.length ? { replies: allReplies } : {}) });
        }
        answered = true;
      } finally {
        for (const r of replies) r.done(answered);
      }
      return true;
    } catch (err) {
      toast({ text: err instanceof Error ? err.message : String(err), tone: "fault" });
      return false;
    }
  };
  /**
   * An answer with nothing of the member's on the files, given on the revisions they were shown (`AnswerCarry.clean`): what is
   * ahead of it, read here as it is pressed, since the screen is gone by the time it runs. For a yes the pins are read
   * again and each file must still be at the head shown, as `confirmYes` holds; a file not drawn yet is read for drafts or
   * edits left on it before, which then go ahead of the answer in its review, as `carry` sends them. The hub hears the
   * review first, then the answer. A yes that may not go says why; a file changed by someone else opens in Compare as the
   * ask comes back.
   */
  const clean = (verdict: "yes" | "no" | null): Ahead | null => {
    const ask = props.ask;
    const list = pins();
    // The files are known, the line is up, and nothing is written, saved or waiting on any of them.
    if (readFor !== ask || !list.length || !lineReady()) return null;
    if (totalNotes() > 0 || list.some((p) => queuedReplies(p.deliverable).size > 0)) return null;
    if (pinsUnsaved(list.map((p) => saves.get(p.deliverable))) || list.some((p) => !!loaded().get(p.deliverable)?.edits)) return null;
    // Nothing moved under the pins: a revision to name, or to compare first, is `carry`'s.
    if (list.some((p) => modelOf(p).state !== "fresh")) return null;
    const shown = new Map(list.map((p) => [p.deliverable, headOf(p)] as const));
    const files = new Map(loaded());
    const unread = list.map((p) => p.deliverable).filter((id) => !files.has(id));
    const member = me();
    // Taken back with Undo while a read is out (`aborted`): nothing of it goes, not the review, and nothing is kept for it.
    return async (aborted) => {
      if (verdict === "yes") {
        let fresh: readonly DeliverablePinRecord[];
        try {
          fresh = (await readPins({ ask })).deliverables ?? [];
        } catch {
          return aborted() ? null : t("asks.pin.couldntCheck");
        }
        if (aborted()) return null;
        const now = fresh.map((p) => ({ pin: p, live: livePinOf(p, files.get(p.deliverable), member) }));
        const lead = now.map((x) => ({ deliverable: x.pin.deliverable, model: askPinModel({ pin: x.live.pin, me: member, edits: x.live.edits }) })).sort((a, b) => Number(b.model.state === "stale") - Number(a.model.state === "stale"))[0] ?? null;
        const stop = approvalCheck({ shown, fresh: now.map((x) => ({ deliverable: x.pin.deliverable, head: x.live.pin.head_revision ?? x.pin.revision ?? null })), lead });
        if (stop) {
          if (stop.compare) compareNext.set(ask, stop.deliverable);
          return t("asks.pin.changed");
        }
      }
      if (!unread.length) return null;
      const left = [...(await pinCarries(unread, () => undefined, (id) => readStartFacts(id, undefined, false))).values()];
      if (aborted()) return null;
      const drafts = left.flatMap((f) => [...f.draftIds]);
      const edits = left.some((f) => f.edits);
      if (drafts.length || edits) await sendDeliverableCommand("deliverable.answer_review", { ask, attached_note_ids: drafts, ...(edits ? { return_edits: true } : {}) });
      return null;
    };
  };
  createEffect(
    () => pins().length > 0,
    (any) => {
      props.onCarry?.(any ? { run: carry, clean } : null);
    },
  );
  // Back after its yes was stopped behind the screen: the file that changed opens in Compare once it is drawn.
  createEffect(
    () => (opened() && !parked() && props.answerable ? pins() : null),
    (list) => {
      const id = list ? compareNext.get(props.ask) : undefined;
      const p = id ? list!.find((x) => x.deliverable === id) : undefined;
      if (!p) return;
      // Only once the pins read say it moved: the list read ahead may still be the one it was pressed on.
      if (askPinModel({ pin: livePinOf(p, untrack(loaded).get(p.deliverable), me()).pin, me: me() }).state !== "stale") return;
      compareNext.delete(props.ask);
      queueMicrotask(() => compare(p));
    },
  );

  // ---- Request changes asks what to change first (bugs/triage #41004) ----
  /** What changes? can be drawn here: the one question is known and the ask's screen hands its field in. */
  const prompts = () => props.part !== undefined && !!props.composer;
  /** What changes? as the ask's screen draws it, its props kept live (a component, never a call read once). */
  const Composer = (p: RequestComposerProps) => untrack(() => props.composer!(p));
  /** Every note that goes with the answer: the pinned files' and the ask's own (a page's, Review's). */
  const totalNotes = () => pinNotes() + Math.max(0, props.extraNotes ?? 0);
  /** What changes? is open in place of the answers (inline, and in Expanded or Compare's foot). */
  const [requesting, setRequesting] = createSignal(false, { ownedWrite: true });
  /** Its words as typed or spoken: held on the part only as the request goes, so Cancel never leaves them on Approve. */
  const [reqText, setReqText] = createSignal("", { ownedWrite: true });
  const [reqDictated, setReqDictated] = createSignal(false, { ownedWrite: true });
  /** What changes?'s mics in use (`onVoice`), by id: one field is drawn inline, and one in the overlay's foot. */
  const [reqMics, setReqMics] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  const onVoice = (mic: string, on: boolean) =>
    setReqMics((was) => {
      if (was.has(mic) === on) return was;
      const next = new Set(was);
      if (on) next.add(mic);
      else next.delete(mic);
      return next;
    });
  /** What Changes?'s fields as drawn (inline, in the overlay's foot): the one in view takes the caret. */
  const reqAreas = new Set<HTMLTextAreaElement>();
  const inView = (el: HTMLElement) => el.isConnected && el.getClientRects().length > 0 && !el.closest("[inert]");
  const focusReq = () => {
    const el = [...reqAreas].find(inView);
    if (!el) return false;
    el.focus({ preventScroll: true });
    el.scrollIntoView({ block: "nearest" });
    return true;
  };
  /**
   * Opened again by itself (Undo, a refused send), What changes? takes the caret once its field is drawn: that may be
   * only after the pins are read, well after it was opened, so the field asks for it as it mounts (`area`).
   */
  let focusWanted = false;
  const areaOf = (el: HTMLTextAreaElement, on: boolean) => {
    if (!on) return void reqAreas.delete(el);
    reqAreas.add(el);
    if (focusWanted) setTimeout(() => focusWanted && focusReq() && (focusWanted = false), 0);
  };
  let section: HTMLElement | undefined;
  /** The focus back on Request changes, in view (the column's, or the overlay's foot), once What changes? closes. */
  const focusRequestButton = () => {
    const list = [...document.querySelectorAll<HTMLButtonElement>(".akp-answers [data-req]")].filter(inView);
    (list.find((b) => section?.contains(b)) ?? list[0])?.focus({ preventScroll: true });
  };
  /**
   * The replies counted (`notesOn`), by file and note. One may be on a draft its file's view has not told yet: counted,
   * and kept back by the send. So while What changes? is open, one is an arrival only once the hub says it can go.
   */
  const countedReplies = () => pins().flatMap((p) => repliesGoing(p.deliverable, draftsOn(p)).map((note) => ({ deliverable: p.deliverable, note, key: `${p.deliverable}\0${note}` })));
  /**
   * Where each pinned file's notes stand as known here: another word once one changed (`notesRev`, as its view reads it
   * again), or, for a file whose view has not told, once the pins are read again (`again`).
   */
  const notesAt = (): ReadonlyMap<string, string> => new Map(pins().map((p) => [p.deliverable, ((rev) => (rev === undefined ? `again ${again()}` : `rev ${rev}`))(loaded().get(p.deliverable)?.notesRev)]));
  /**
   * Those the hub was asked about for the prompt open now, or that the send it opened after kept back, each with where
   * its file's notes stood then (`notesAt`); undefined, one kept back whose last asking got no answer.
   */
  let repliesAsked = new Map<string, string | undefined>();
  /**
   * The newest asking about each, by its number (`askings`), never by where its file's notes stood: one that left the
   * count and came back is asked about again with its file's notes unchanged.
   */
  let repliesNewest = new Map<string, number>();
  let askings = 0;
  /** Those of them known to be on a draft: the hub said so, or that send kept them back. No answer leaves one held. */
  let repliesHeld = new Set<string>();
  /** How many askings about each are still on their way: its file's notes may change before the first is answered. */
  let repliesPending = new Map<string, number>();
  /** Those whose newest asking got no answer while an older one was still on its way: that one may yet say. */
  let repliesUnsaid = new Set<string>();
  /** Those of them that can go: not on a draft, or the hub could not say of one it had never said was. */
  const [repliesCleared, setRepliesCleared] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  /** What is known to go with the answer: the drafts, the ask's own notes, and the replies cleared. */
  const sendableNotes = createMemo(() => totalNotes() - countedReplies().filter((r) => !repliesCleared().has(r.key)).length);
  createEffect(
    () => (requesting() ? { counted: countedReplies(), at: notesAt(), cleared: repliesCleared() } : null),
    (now) => {
      if (!now) return;
      const { counted, at, cleared } = now;
      // One no longer counted (sent, removed, its draft told) is asked about again if it comes back.
      const keys = new Set(counted.map((r) => r.key));
      for (const key of [...repliesAsked.keys()]) {
        if (keys.has(key)) continue;
        repliesAsked.delete(key);
        repliesNewest.delete(key);
        repliesHeld.delete(key);
        repliesUnsaid.delete(key);
      }
      setRepliesCleared((was) => ([...was].every((key) => keys.has(key)) ? was : new Set([...was].filter((key) => keys.has(key)))));
      const asked = repliesAsked;
      const held = repliesHeld;
      // One kept back is asked about again only once its file's notes changed: its draft may have been sent elsewhere.
      const fresh = counted.filter((r) => !asked.has(r.key) || (!cleared.has(r.key) && asked.get(r.key) !== at.get(r.deliverable)));
      const asking = ++askings;
      for (const r of fresh) {
        asked.set(r.key, at.get(r.deliverable));
        repliesNewest.set(r.key, asking);
        repliesPending.set(r.key, (repliesPending.get(r.key) ?? 0) + 1);
        repliesUnsaid.delete(r.key);
      }
      for (const id of new Set(fresh.map((r) => r.deliverable))) {
        const mine = fresh.filter((r) => r.deliverable === id);
        const here = new Set([...untrack(() => queuedReplies(id)).keys()].filter((note) => !mine.some((r) => r.note === note)));
        void askGoneReplies(id, here).then(({ drafts, unanswered }) => {
          // Opened again since: what that send kept back stands.
          if (asked !== repliesAsked) return;
          const go: string[] = [];
          for (const r of mine) {
            const pending = repliesPending.get(r.key)! - 1;
            repliesPending.set(r.key, pending);
            if (!asked.has(r.key)) continue;
            // Heard on a draft, if by an older asking: held, should the newer one get no answer.
            if (drafts.has(r.note)) held.add(r.key);
            // One asked about again since is otherwise that newer asking's to say.
            if (repliesNewest.get(r.key) === asking) {
              if (unanswered.has(r.note)) repliesUnsaid.add(r.key);
              else {
                repliesUnsaid.delete(r.key);
                if (!drafts.has(r.note)) go.push(r.key);
              }
            }
            if (!repliesUnsaid.has(r.key)) continue;
            // The newest got no answer. One held stays so, and is asked about again the next time its file is read; any
            // other can go, but only once no other asking is left that may say it is on a draft.
            if (held.has(r.key)) asked.set(r.key, undefined);
            else if (pending > 0) continue;
            else go.push(r.key);
            repliesUnsaid.delete(r.key);
          }
          if (go.length) setRepliesCleared((was) => new Set([...was, ...go]));
        });
      }
    },
  );
  const openRequest = (at = notesAt()) => {
    // Every reply still counted was just kept back by the send (`carry`), which asked at `at`; opened at the press,
    // there is none.
    repliesAsked = new Map(countedReplies().map((r) => [r.key, at.get(r.deliverable)]));
    repliesNewest = new Map();
    repliesHeld = new Set(repliesAsked.keys());
    repliesPending = new Map();
    repliesUnsaid = new Set();
    setRepliesCleared(new Set<string>());
    setRequesting(true);
    flush();
    focusReq();
  };
  /** Cancel or Escape: the words dropped, from the part too, and the answers back with the focus on Request changes. */
  const cancelRequest = () => {
    if (props.part) dropRequest(props.ask, props.part);
    else setRequesting(false);
    flush();
    focusRequestButton();
  };
  /** The request sent: its words held on the part (the no carries them, `joinNotes`), and kept for an Undo. */
  const sendRequest = (e: MouseEvent) => {
    const part = props.part;
    if (!part) return;
    const note = reqText();
    hold(props.ask, part, note.trim() ? { note, dictated: reqDictated() ? true : undefined } : { note: undefined, dictated: undefined });
    rememberRequest(props.ask, part, note, reqDictated());
    props.onAnswer(e, "no");
  };
  /** What changes? closed and emptied, its words let go from the part too (Cancel, or notes taking over). */
  const dropRequest = (ask: string, part: string) => {
    focusWanted = false;
    setRequesting(false);
    setReqText("");
    setReqDictated(false);
    hold(ask, part, { note: undefined, dictated: undefined });
    forgetRequest(ask, part);
  };
  // Drawn again for an ask whose request was refused, or opened again by Undo: What changes? is open with its words,
  // the caret in it. Only a change request sent from here brings it back (`recallRequest`), never a comment written
  // elsewhere (a thread's card). Another ask (or part) starts closed. Notes arriving take over (Send notes, one tap)
  // only while it holds nothing; with words in it, it stays, and its send carries the words and the notes.
  // Arriving is more that can go (`sendableNotes`), never the same ones told again by a sync, nor a reply counted that
  // the send keeps back (on a note still a draft): the prompt then stays for the words. Once the file's view tells that
  // draft, the draft itself can go, and it takes over though the count is the same.
  // Nor does it take over while What changes?'s mic is in use, as closing it would end the recording: what arrived
  // meanwhile counts as arriving once the mic rests, and takes over then if no words came of it. The answers drawn in its
  // place come under the pointer by themselves, so a press already on its way there never answers (`focusQueue.ts`).
  let reqFor = "";
  let wasSendable = 0;
  createEffect(
    () => [props.ask, props.part ?? "", props.answerable && props.verdict, totalNotes(), sendableNotes(), reqMics().size > 0] as const,
    ([ask, part, can, notes, sendable, voiced]) => {
      const k = `${ask}\0${part}`;
      if (k !== reqFor) {
        reqFor = k;
        focusWanted = false;
        setRequesting(false);
        setReqText("");
        setReqDictated(false);
      }
      const noted = notes > 0;
      const arrived = sendable > wasSendable;
      wasSendable = voiced ? Math.min(wasSendable, sendable) : sendable;
      if (!part) return;
      // The part's own words win over the copy (edited on a thread's card since the Undo); a request too old to open
      // again takes its words, still held as sent, with it (`recallRequest`).
      const recalled = recallRequest(ask, part, heldNow(ask, part));
      if (recalled && "letGo" in recalled) hold(ask, part, { note: undefined, dictated: undefined });
      if (noted) {
        if (arrived && !voiced && untrack(requesting) && !untrack(reqText).trim()) {
          moved([`ask:${ask}`]);
          dropRequest(ask, part);
        }
        return;
      }
      if (!can || untrack(requesting)) return;
      const back = recalled && "reopen" in recalled ? recalled.reopen : null;
      if (!back) return;
      hold(ask, part, { note: back.note, dictated: back.dictated ? true : undefined });
      setReqText(back.note);
      setReqDictated(back.dictated);
      setRequesting(true);
      // The caret once its field is drawn: now if it already is (once this update settles), else as it mounts.
      focusWanted = true;
      setTimeout(() => focusWanted && focusReq() && (focusWanted = false), 0);
    },
  );

  /** The answer a button sends (`keepPlace.ts`): Compare sends none. */
  const answersOf = (does: "approve" | "compare" | "request") => (does === "compare" ? undefined : does === "approve" ? "yes" : "no");
  const press = (e: MouseEvent, does: "approve" | "compare" | "request") => {
    if (does === "compare") {
      const p = lead()?.pin;
      if (p) compare(p);
      return;
    }
    if (does === "request" && props.part !== undefined && prompts() && shouldPromptForChanges({ notes: totalNotes(), hasComment: commentHeld(heldOf(props.ask, props.part)), composerOpen: requesting() })) return openRequest();
    if (does === "approve" && props.part !== undefined) forgetRequest(props.ask, props.part);
    props.onAnswer(e, does === "approve" ? "yes" : "no");
  };
  const answerable = () => props.answerable && props.verdict && !!model();
  // ---- Several files (`asks_notices_ux_v2`): one in view at a time, by their tabs. Every one is read at once all the same,
  // out of sight in the same place: the answers speak for the edits and the unsaved words on each, opened or not. Not
  // offered, they stand under each other ----
  const tabbed = createMemo(() => pins().length > 1 && hasFeature("asks_notices_ux_v2"));
  const [tab, setTab] = createSignal<string | null>(null, { ownedWrite: true });
  /** What a step from one pin's bar carries to the next one's. */
  const fileStep = stepHold();
  /**
   * The next pin over the window in this one's place, in its tab too, so closing lands on the file last shown. One frame
   * lets go before the other covers the page (`PinFrame`): taken over in one go, the first one's undo would leave the ask
   * under the second live. All in one task: nothing is painted between.
   */
  const stepPin = (id: string, dir: StepDir, by: StepBy) => {
    const ids = pins().map((p) => p.deliverable);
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
  /** The pins, in their tabs' order, for the one open over the window. One pin has no steps, but its arrows are its own. */
  const among = (id: string): FileSiblings | null => {
    if (open()?.deliverable !== id) return null;
    const all = pins();
    const n = all.findIndex((p) => p.deliverable === id);
    if (n < 0) return null;
    return { at: n, total: all.length, counted: true, name: all[n]!.name ?? "", before: all[n - 1]?.name, after: all[n + 1]?.name, onStep: (dir, by) => stepPin(id, dir, by), heldStep: fileStep.heldFor(id) };
  };
  /** The file in view: the one open over the window, else the tab picked, else the one pressed on its card, else the first. */
  const at = createMemo(() => ((ids) => [open()?.deliverable, tab(), expandedFile(props.ask)].find((id) => !!id && ids.includes(id)) ?? ids[0] ?? null)(pins().map((p) => p.deliverable)));
  const panel = (id: string) => `akp-${props.ask}-${id}`;
  const answers = (oneLine: boolean) => (
    <Show when={answerable() && model()}>
      {(m) => (
        <div class={["akp-answers", { "is-line": oneLine, "is-req": requesting() && prompts() }]} role="group" aria-label={t("asks.yourAnswer")}>
          <Show
            when={requesting() && prompts()}
            fallback={
              <>
                <button type="button" class="btn pri" data-answers={answersOf(m().primary.does)} disabled={props.busy} data-req={m().primary.does === "request" ? "" : undefined} onClick={(e) => press(e, m().primary.does)}>
                  {m().primary.label}
                </button>
                <button type="button" class="btn" data-answers={answersOf(m().secondary.does)} disabled={props.busy} data-req={m().secondary.does === "request" ? "" : undefined} onClick={(e) => press(e, m().secondary.does)}>
                  {m().secondary.label}
                </button>
              </>
            }
          >
            <Composer
              line={oneLine}
              text={reqText()}
              busy={!!props.busy}
              why={props.why ?? ""}
              thread={props.thread ?? undefined}
              project={props.project ?? undefined}
              area={areaOf}
              onText={(v, spoken) => {
                setReqText(v);
                if (spoken) setReqDictated(true);
                else if (!v.trim()) setReqDictated(false);
              }}
              onVoice={onVoice}
              onCancel={cancelRequest}
              onSend={sendRequest}
            />
          </Show>
        </div>
      )}
    </Show>
  );
  return (
    <Show
      when={pins().length > 0}
      fallback={
        <>
          <Show when={shown() === "loading"}>
            <PinsWait label={askPinsWords(props.pinnedCount).loading} focus={retrying()} />
          </Show>
          <Show when={shown() === "error"}>
            <PinsFailed label={askPinsWords(props.pinnedCount).failed} onRetry={retry} />
          </Show>
        </>
      }
    >
      <section class="akpin" data-tabs={tabbed() ? "" : undefined} ref={(el) => (section = el)} aria-label={pins().length > 1 ? t("asks.pin.files") : t("asks.pin.file")}>
        {/* The cue's place is always drawn, the cue only when there is one: put in ahead of the file, it set off the
            sheets' sibling and `:first-child` rules (`>*+*`, `tr+tr>*`), which mark everything beside it, and the browser
            styled the whole file (a sheet's 1,600 cells) again before the next frame
            (deliverables-askpin-save.test.mjs counts it). */}
        <div class="akp-cue-at">
          <Show when={model()?.cue}>
            <p class={["akp-cue", { "is-loud": !!model()?.loud }]} role="status">
              {model()!.cue}
            </p>
          </Show>
        </div>
        <Show when={tabbed()}>
          <FileTabs files={pins().map((p) => ({ id: p.deliverable, name: p.name, media: p.media_type }))} at={at()} label={t("asks.files")} panel={panel} onPick={setTab} />
        </Show>
        <For each={opened() ? pins().map((p) => p.deliverable) : []}>
          {(id) => (
            <Show when={pins().find((p) => p.deliverable === id)}>
              {(p) => (
                <div class="akp-slot" id={panel(id)} role={tabbed() ? "tabpanel" : undefined} aria-label={tabbed() ? p().name : undefined} data-away={tabbed() && at() !== id ? "" : undefined}>
                <PinnedFile
                  pin={p()}
                  picked={picked().get(id) ?? null}
                  onPickRevision={(r, opts) => pickRev(id, opts?.latest && r.id === p().revision ? null : r)}
                  head={livePinOf(p(), loaded().get(id), me()).pin.head_revision ?? null}
                  open={open()?.deliverable === id ? open()!.placement : "panel"}
                  onOpen={(pl) => setOpen(pl === "panel" ? null : { deliverable: id, placement: pl })}
                  onSaveCheck={(c) => void (c ? saves.set(id, c) : saves.delete(id))}
                  siblings={among(id)}
                  foot={answerable() ? answers(true) : undefined}
                  onLoaded={(l) => {
                    const head = l.head?.id ?? null;
                    const moved = heads.has(id) && heads.get(id) !== head;
                    heads.set(id, head);
                    setLoaded((m) => new Map(m).set(id, l));
                    if (moved) setAgain((n) => n + 1);
                    for (const w of [...headWaits]) if (w.id === id && w.before !== head) w.done();
                  }}
                />
                </div>
              )}
            </Show>
          )}
        </For>
        <Show when={props.foot} fallback={answers(false)}>
          {(foot) => <Portal mount={foot()}>{answers(false)}</Portal>}
        </Show>
      </section>
    </Show>
  );
}

/**
 * One pinned file: in the column, or over the window (Expanded, Compare). Expand and Back keep the one mount: nothing is
 * read or drawn again, and its scroll, zoom and unsaved edits stay (`#59658`). Back from Compare runs the file's close
 * steps (Office saves first) and mounts the file again in the column.
 */
function PinnedFile(props: {
  pin: DeliverablePinRecord;
  /** The revision switched to here (`Rev N ▾`, the head button, the proposal pill); null: the pinned one. */
  picked?: string | null;
  onPickRevision?: (r: DeliverableRevisionRecord, opts?: { latest?: boolean }) => void;
  /** The head as the file is here (`livePinOf`): what Compare compares the pinned revision with. */
  head?: string | null;
  open: DeliverablePlacement;
  onOpen: (p: DeliverablePlacement) => void;
  /** The ask's other pins, while this one is open over the window. */
  siblings?: FileSiblings | null;
  foot?: JSX.Element;
  onLoaded: (l: DeliverableLoaded) => void;
  /** Hands the ask this file's save state (`saveCheck`): null once no surface of it is mounted. */
  onSaveCheck?: (check: DeliverableSaveCheck | null) => void;
}): JSX.Element {
  const [mount, setMount] = createSignal(0, { ownedWrite: true });
  /** The file's close steps, and the save state handed on: the newest mount's, never cleared by an older mount going after it. */
  let check: (() => Promise<boolean>) | null = null;
  const closeCheckOf = () => {
    let mine: typeof check = null;
    return (c: typeof check) => {
      if (c) mine = check = c;
      else if (mine && check === mine) check = null;
    };
  };
  let save: DeliverableSaveCheck | null = null;
  const saveCheckOf = () => {
    let mine: DeliverableSaveCheck | null = null;
    return (c: DeliverableSaveCheck | null) => {
      if (c) mine = save = c;
      else if (!mine || save !== mine) return;
      else save = null;
      props.onSaveCheck?.(save);
    };
  };
  const back = () => {
    props.onOpen("panel");
    setMount((n) => n + 1);
  };
  /** Back from Expanded: the same mount, in the column again. */
  const collapse = () => props.onOpen("panel");
  const expanded = () => !placementCloses(shown(), "panel");
  const escape = async () => {
    if (expanded()) return collapse();
    if (check && !(await check())) return;
    back();
  };
  /** Every pin stays mounted, so a step closes nothing; from Compare it does, and mounts that file again in the column. */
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
  // Open over the ask, the file is left with it: its close steps run first, whichever way the ask is left.
  onCleanup(guardInPlace({ open: () => props.open !== "panel", save: () => save, check: () => check }));
  /** The placement the surface is given. */
  // A phone keeps Compare (Review from the banner opens it), drawn for its width as Compare is anywhere.
  const shown = (): DeliverablePlacement => (phone() ? (props.open === "compare" ? "compare" : props.open === "panel" ? "panel" : "mobile") : props.open);
  /**
   * Compare's two sides. A pinned proposal is what would come after: on the main side (`rev`), what it was proposed
   * against (or the head) before it. A pinned committed revision the head moved past stays before the head.
   */
  const proposed = () => props.pin.pinned_state === "proposed";
  const compareBefore = () => (proposed() ? (props.pin.compare_from ?? props.head ?? props.pin.head_revision ?? null) : (props.pin.revision ?? null));
  const compareAfter = () => (proposed() ? (props.pin.revision ?? null) : (props.head ?? props.pin.head_revision ?? null));
  return (
    <PinFrame placement={props.open} onEscape={() => void escape()} unsaved={() => !expanded() && !!save && save() !== null} steps={async () => expanded() || !check || (await check())}>
      <Show when={`${props.pin.deliverable}#${mount()}`} keyed>
        {(_key) => {
          const saveCheck = saveCheckOf();
          const closeCheck = closeCheckOf();
          return (
            <DeliverableView
              target={{ kind: "deliverable", id: props.pin.deliverable, compare: props.open === "compare" ? compareBefore() : null }}
              rev={props.open === "compare" ? compareAfter() : (props.picked ?? props.pin.revision ?? null)}
              // Version history (`Rev N ▾`) in the ask too: the pin shows the revision picked, Pinned only on its own.
              onPickRevision={props.onPickRevision}
              pin={props.pin}
              pinned
              context="ask"
              placement={shown()}
              onPlacementChange={(pl) => {
                const from = shown();
                props.onOpen(pl === "compare" ? "compare" : pl === "fullpage" ? "fullpage" : "panel");
                // Only a move that ran the surface's close steps mounts it again, as Back from Compare does.
                if (placementCloses(from, pl)) setMount((n) => n + 1);
              }}
              // In the column again: the same mount from Expanded, mounted again from Compare (its close steps run first).
              onClose={props.open !== "panel" ? () => (expanded() ? collapse() : back()) : undefined}
              closeKeeps={expanded()}
              siblings={siblings()}
              nameHint={props.pin.name}
              closeCheck={closeCheck}
              saveCheck={saveCheck}
              // Expanded and Compare carry the ask's answers in one line; nothing when there are none to give.
              foot={props.open !== "panel" ? props.foot : undefined}
              onLoaded={props.onLoaded}
              onSaid={(w) => toast(w)}
            />
          );
        }}
      </Show>
    </PinFrame>
  );
}
