// One ask filling the main column (`#/needs/<ask>`, Asks v2 slice 4, Focus): opened from Needs you's list, a step of
// its stepper, the next after an answer, or a chip of it in a thread. Its header carries Back and, opened from the list,
// the count and a stepper (J and K step the same way, Escape returns to the list on the row that was open). Then its
// title, where it comes from (its project, who asked in which thread, the task it is about, each a way there, and Open
// thread beside Copy ID), the ledger (`Ledger.tsx`), what it shows, what it rests on, and every question asked now on
// one page (`Questions.tsx`) with the answer bar docked at its foot. Answered from the list's order, the next ask opens
// by itself; after the last, the list. Answered or withdrawn, it is read here as it ended.

import { inboxBeside, inboxWide } from "../shell/inboxSplit";
import { For, Match, Show, Switch, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { go, goBack, hashOf, phone, place } from "../route";
import { useCrumbName } from "../shell/crumbNames";
import { climb, type Crumb } from "../shell/breadcrumbs";
import { ScreenTrail } from "../shell/ScreenTrail";
import { trailThread } from "../shell/useTrail";
import { Words } from "../md/Words";
import { send } from "../sync";
import { asksMember, useModel } from "../model";
import { Ic, cap, now, str } from "../ui";
import { hapticNotify } from "../platform/haptics";
import { canMessageThread } from "../thread/messageable";
import { SelectionMenu } from "../thread/SelectionMenu";
import { addCite } from "../thread/cites";
import { toast } from "../kit/Toast";
import { Confirm } from "../kit/Sheet";
import type { Sink } from "../review/Review";
import { Decided, decision, PartControls, Refused, RewriteWatch, answerEach, answerStart, answered, answeredAt, joinNotes, options, wordsTaken } from "./AskCard";
import { confirms, flushEdits } from "./askEditSend";
import { SecretPart, focusSecretIn, isSecretPart } from "./SecretPart";
import { hasFeature } from "../features";
import { saysItAll, type Glance } from "./AnswerGlance";
import { glanceOf, sendWords, stateOf } from "./answerWords";
import type { QState } from "./answerWords";
import { sameContent } from "./sameContent";
import { CUA_PART_HEADING, ComputerUsePart, isComputerUsePart } from "./ComputerUsePart";
import { SpendApprovalPart, VaultSpendPart, isLinkSpendPart, spendHeading } from "./SpendApprovalPart";
import { VaultUnlockPart } from "./VaultUnlockPart";
import { CardSavePart } from "./CardSavePart";
import { isCardSavePart, isLockedSpendPart, isVaultUnlockPart } from "./vaultLocked";
import { CONNECT_PART_HEADING, ConnectHeading, ConnectPart, drawsAsConnect } from "./ConnectPart";
import { OutwardDraftPart, isOutwardDraftPart } from "./OutwardDraftPart";
import { outwardDraftsOffered } from "./outwardDraftOffered";
import { PreflightApprovalPart, isPreflightPart } from "./PreflightApprovalPart";
import { CardAnsweredPart, CardApprovalPart } from "./CardApprovalPart";
import { shareChoiceOf, shareSaid } from "./cardApproval";
import { drawsCardApproval } from "../chat/cardsData";
import { SecretLeasePart, isSecretLeasePart } from "./SecretLeasePart";
import { PageReview, PageView } from "./PageReview";
import { askedPage, tookAskPage } from "./askPage";
import { ReviewBlocks, ScriptCard, usePlaces } from "./ReviewBlocks";
import { programsKey, scriptApproval } from "./sweepApprove";
import { categoryOf, pluginPart } from "./native";
import { ANSWER_EARLIER, REWRITTEN, THIS_STOPPED, canAlways, faultKindOf, isRewrittenRefusal, refusalWords, stoppedPart } from "./refusal";
import { answering, partsHeard, useAskRow } from "./askRow";
import { activePartIds, closesWith } from "./when";
import { byItself, goingUp, sendable as canSend, touched } from "./ownPage";
import { inKeptOrder, leavesBehind, planBefore, waitsOn } from "./planOwn";
import type { PlanPage } from "./planOwn";
import { outsideOrDeleting } from "./quick";
import { isElsewherePart, isOwnPart, lateOwnPart, ownGoesAtOnce } from "./ownParts";
import type { Value } from "./when";
import { dismissChanged, heldNow, heldOf, hold, refusedAsRewritten, release, unseenSince } from "./held";
import { commentFold } from "./commentFold";
import { expectRev } from "./expect";
import { withOnce } from "./ShownOnce";
import { armSetup } from "./setupPush";
import type { SetupPush } from "./setupPush";
import { answerBehind, answerManyNow, atOnceNow, batchGoesAtOnce, beginAtOnce, endAtOnce, goesAtOnce, leaveAtOnce, trackAnswer } from "./sendRow";
import { canRecallAnswer, waitsLonger } from "./recall";
import { isLeaving, stay } from "./leaving";
import { inboxOrder, parkedAs, readyNext } from "./inboxOrder";
import { useParked, whileShown } from "../thread/parked";
import { sayFault, unsay } from "./UndoToast";
import { cameBackAt, comesBackAt, keepPlace, placeOf } from "./keepPlace";
import type { Place } from "./keepPlace";
import { whoMid } from "./secretWords";
import type { Ahead, AtOnce, Settled } from "./sendRow";
import { sendDraft } from "./Draft";
import { askNotesFor, clearAskNotes } from "./askNotes";
import { openNotesOf, revalidatePages } from "./pageCache";
import { askPageIds, firstOpenPart, reviewNotes } from "./askReviewNotes";
import { notesGoing, notesLanded } from "./pageNotes";
import { WORDS, optionLabel, stagedValue } from "./rowAnswer";
import { dictatingIn } from "../dictation/voiceHost";
import { cardKind } from "./proposalFacts";
import type { Placing } from "./proposalFacts";
import { BundleActs, BundleStrip, ScopeHead, stageAll, useBulk, useBundle } from "./BundleReview";
import { pickedAny } from "./bundleScope";
import { stopAt, stopSeen, stoppedIn } from "./stopped";
import { AnswerBar, CommentField, CommentIcon, PartLead, Question, RequestComposer, VERDICTS, carded, headingOf, missingOf, spendAmount } from "./Questions";
import type { Missing } from "./Questions";
import { Backing, Ledger } from "./Ledger";
import { OpenSource, ProjectTag, useSource } from "./Provenance";
import { AskOrigin } from "./AskOrigin";
import { AskPin, comparesNext, type AnswerCarry, type CarryEnd } from "./AskPin";
import { pinsExpected } from "./askPin";
import { KEEP_LIVE } from "./PinFrame";
import { CopyIdButton } from "../CopyId";
import { AskMoreMenu, Dismissed, isDismissal, isDismissingAsk, stateWord } from "./DismissAsk";
import { askPopoutTarget, isPopoutWindow, offersPopout, openInNewWindow } from "../shell/popout";
import { SnoozeMenu, snoozedUntil } from "../shell/settle";
import { arriveFrom, handOff, handingOver } from "../kit/handoff";
import { byHand } from "./byHand";
import { leftAsk } from "./cleared";
import { backToList, listPlace, openAsk } from "./openAsk";
import { inboxPlace, inboxScopeOf } from "./inboxScope";
import { advanced, clickStart, moved, nextOpen, openedFromList, pressCounts, pressSettled, pressTime, rememberQueue, showToast, toastText } from "./focusQueue";
import { aboutAsk } from "./askToast";
import { createMenuController } from "@ui-sdk/solid/menu";
import { RQ_ARROWS, RQ_COMPOSITES, RQ_CONTROLS, RQ_OWN_KEYS, RQ_POPUPS, RQ_PRIMARY, classifyReviewQueueKey, completeReviewQueue, exitReviewQueue, inPath, isQueueActedOn, isReviewQueueActive, nextReviewAsk, openRequestField, recordQueueAction, reviewQueue, reviewQueuePosition, rqOptionInputs, unrecordQueueAction } from "./reviewQueue";
import { titleOf } from "./askTitle";
import type { QueueAction } from "./reviewQueue";
import { rememberedRequest } from "./requestChanges";
import { QueueSnooze, QueueSteps, ReviewQueueBar, ReviewQueueKeys, SingleAskFocusBar } from "./ReviewQueueBar";
import { collapseExpandedAsk, expandAsk, expandedFromSplit, isAskExpanded } from "./askExpand";
import type { About } from "./askToast";
import { AccessRequestPage, isAccessRequestId } from "../settings/integrations/AccessRequestCard";
import "./ask-view.css";
import "./askFoot";
import "./ask-expand.css";
import "../design/asks-focus.css";
import "./ask-stage.css";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { lessMotion } from "../appearance/motion";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

export { spendAmount };


const spec = (p: Row) => (p.spec ?? {}) as Row;
/** A part answered on its own inside a step of several: the step is felt once, as a whole. */
const QUIET = { quiet: true } as const;

/** The filled answer A and the Review queue's Enter press, never an open What changes?'s send: the queue's Enter hint reads the same (`RQ_PRIMARY`). */
const PRIMARY = RQ_PRIMARY;
/** What changes?, open in this ask and in view (`openRequestField`, as the Enter hint reads it): the caret put in it. Whether there was one. */
function focusOpenRequest(root: ParentNode | null | undefined): boolean {
  const field = openRequestField(root);
  if (!field) return false;
  field.focus({ preventScroll: true });
  return true;
}

/** The kinds that show something to judge, read before what they rest on. */
const JUDGED = new Set(["approve", "change", "draft", "page", "sign_off", "spend", "outward_draft", "preflight_approval", "card_save"]);

/** Why an open ask is only read here (`asksMember` says it is not the member's to answer), in a few words. */
export function readOnlyWhy(a: Row): string {
  if (a.for_hive) return t("asks.view.hive");
  if (a.held) return t("asks.view.onHold");
  return "";
}

/** The options an answer chose, by id. */
export function chosenOf(p: Row): string[] {
  const v = ((p.answer as Row | undefined)?.value ?? {}) as Row;
  return str(v.kind) === "chosen" ? ((v.options as unknown[] | undefined) ?? []).map(str) : [];
}

/** A part read as it stands, not answered here: what it showed and asked, then its answer, or Not answered. */
function ReadPart(props: { ask: Row; part: Row; id: string; n: number | null; thread: string | null; watch: () => unknown; placing?: Placing; under?: string }): JSX.Element {
  const s = () => spec(props.part);
  const k = () => str(s().kind);
  const pid = () => str(props.part.id);
  const answer = () => props.part.answer as Row | undefined;
  const opts = () => options(props.part);
  const chosen = createMemo(() => chosenOf(props.part));
  return (
    <section class={{ "akv-pt": true, akq: true, "akq-card": carded(props.part) }} data-part={pid()} aria-labelledby={props.under ? `${props.under} ${props.id}-h` : `${props.id}-h`}>
      <h2 class="akq-h" id={`${props.id}-h`} tabindex="-1" aria-level={props.under ? 3 : undefined}>
        <Show when={props.n !== null}>
          <span class="n num">{props.n}</span>
        </Show>
        <span class="akv-q">{headingOf(props.part)}</span>
      </h2>
      <div class="akq-b">
        <PartLead ask={props.ask} part={props.part} id={props.id} live={false} placing={props.placing} />
        <Show when={!cardKind(props.ask, props.part)}>
          <ReviewBlocks blocks={props.part.blocks} ask={str(props.ask.id)} part={null} thread={props.thread} id={`${props.id}-bk`} live={false} watch={props.watch} plugin={pluginPart(props.ask, props.part)} />
        </Show>
        <Show when={opts().length > 0}>
          <ol class="lgo akv-os" aria-label={t("asks.view.options")}>
            <For each={opts()}>
              {(o) => {
                const on = () => chosen().includes(str(o.id));
                return (
                  <li class="akv-o" data-chosen={on() ? "" : undefined}>
                    <p class="ol">
                      <Show when={on()}>
                        <Ic i="i-check" class="ic s akv-ck" />
                      </Show>
                      <b>{optionLabel(str(o.label), props.part.recommended === o.id) || str(o.id)}</b>
                      <Show when={on()}>
                        <span class="sr">{t("asks.view.chosen")}</span>
                      </Show>
                      <Show when={props.part.recommended === o.id}>
                        <span class="rt">{t("asks.recommended")}</span>
                      </Show>
                    </p>
                    <Show when={str(o.consequence)}>
                      <Words text={str(o.consequence)} id={`${props.id}-o-${str(o.id)}`} class="q akm" />
                    </Show>
                  </li>
                );
              }}
            </For>
          </ol>
        </Show>
        <Show when={k() === "draft"}>
          <Show when={str(s().quoted)}>
            <blockquote class="qt akv-qt">
              <Words text={str(s().quoted)} id={`${props.id}-qt`} class="akm" />
            </blockquote>
          </Show>
          <section class="rs" aria-labelledby={`${props.id}-to`}>
            <h3 id={`${props.id}-to`}>{t("asks.to", { who: str(s().recipient) })}</h3>
            <Words text={str(s().text)} id={`${props.id}-dr`} class="rp-p drf akm" />
          </section>
        </Show>
        <Show when={k() === "connect" && str(s().account)}>
          <p class="q">{t("asks.view.signIn", { account: str(s().account) })}</p>
        </Show>
        <Show when={k() === "page" && str(s().page)}>
          <PageReview page={str(s().page)} id={`${props.id}-pg`} live={false} full watch={props.watch} />
        </Show>
        <Switch>
          <Match when={answer()}>
            <div class="rd-dec akv-dec">
              <Decided part={props.part} key={`akv-${str(props.ask.id)}-${pid()}`} full line={drawsCardApproval(props.part) ? shareSaid(props.part, !!str(props.ask.project)) : undefined} />
            </div>
          </Match>
          <Match when={str(props.ask.state) === "answered"}>
            <p class="q akv-na">{t("asks.notAnswered")}</p>
          </Match>
        </Switch>
      </div>
    </section>
  );
}

/** An ask's page; an integration access request's (Integrations 8.2) is its own, drawn from the request's row. */
export function AskView(props: { id: string }): JSX.Element {
  return (
    <Show when={!isAccessRequestId(props.id)} fallback={<AccessRequestPage id={props.id} />}>
      <AskOfRecord id={props.id} />
    </Show>
  );
}

/** The page's foot while something else draws its answers into it: gone, it is said gone. */
function FootSlot(props: { kind: string; onEl: (el: HTMLElement | null) => void }): JSX.Element {
  onCleanup(() => props.onEl(null));
  return <div class="akb akb-slot" data-for={props.kind} role="group" aria-label={t("asks.yourAnswer")} ref={(el: HTMLDivElement) => props.onEl(el)} />;
}

/** Two states of one question that read and send the same. */
function sameQ(a: QState, b: QState): boolean {
  return (
    a.part === b.part &&
    a.skipped === b.skipped &&
    a.words === b.words &&
    a.notes === b.notes &&
    a.sendsNotes === b.sendsNotes &&
    a.uploading === b.uploading &&
    a.noteUploading === b.noteUploading &&
    a.files.length === b.files.length &&
    a.files.every((f, i) => f === b.files[i]) &&
    JSON.stringify(a.value) === JSON.stringify(b.value)
  );
}

function AskOfRecord(props: { id: string }): JSX.Element {
  const m = useModel();
  /** Drawn ahead of its turn, or just left (`AskPanes.tsx`): out of sight, it takes no key and no focus, and moves nothing. */
  const parked = useParked();
  // One made ready keeps the classes it is shown with, so showing it styles nothing in it again. It says no ask of its
  // own (`data-ask`) until then: what looks for an ask by its id, or for the one on screen, never finds one no one sees.
  const stands = parkedAs(parked);
  const got = useAskRow(() => props.id, parked);
  const live = got.row;
  // An update from its asker (`ask.update`) while the ask is open here waits for the member (DESIGN.md, Update strip):
  // nothing moves until Show changes; what they typed and picked stays (`held.ts`). Anything else (an answer, the ask
  // closing, an ask read for the first time) shows at once.
  const [kept, setKept] = createSignal<Row | undefined>(undefined, { ownedWrite: true });
  const updatesOf = (r: Row | null | undefined) => ((r?.updates as unknown[] | undefined) ?? []).length;
  // Out of sight nothing of it is being read: it is drawn as its asker has it now.
  createEffect(
    () => [live(), parked()] as const,
    ([l, away]) => {
      if (!l) return;
      const k = untrack(kept);
      if (!k || away || str(l.state) !== "open" || updatesOf(l) <= updatesOf(k)) setKept(() => l);
    },
  );
  /** An update from its asker the member has not looked at yet. */
  const waiting = () => {
    const l = live();
    const k = kept();
    return !!l && !!k && !parked() && str(l.state) === "open" && updatesOf(l) > updatesOf(k);
  };
  const ask = () => (waiting() ? kept() : live());
  // Answered, it leaves the device's copy: a crumb and a Back to it read the title said here.
  useCrumbName(
    (id) => ({ kind: "needs", ask: id }),
    () => [str(ask()?.id), ask() ? titleOf(ask()!) : ""],
  );
  const [changesOpen, setChangesOpen] = createSignal(false);
  const src = useSource(ask);
  const parts = createMemo(() => ((ask()?.parts as Row[] | undefined) ?? []));
  const state = () => str(ask()?.state);
  const open = () => state() === "open";
  const threadId = () => str(ask()?.thread) || null;
  // Its own project, or none (a Home ask): never the one on screen.
  const project = () => src.askProject();
  const member = () => {
    const a = ask();
    return !!a && asksMember(a);
  };
  // Answered here now: open, the member's, and no answer settling, nor one given and still to be sent (`leaving.ts`).
  const answerable = () => open() && member() && !got.settling() && !isLeaving(props.id);
  const why = () => {
    const a = ask();
    return a && open() && !member() ? readOnlyWhy(a) : "";
  };
  const [page, setPage] = createSignal<string | null>(null);
  // A page the ask brings, opened from its card (`askPage.ts`): open here, Back to the ask returning to the ask.
  createEffect(
    () => askedPage(props.id),
    (pg) => {
      if (!pg) return;
      setPage(pg);
      tookAskPage();
    },
  );

  /** Notes and replies written on the files the ask pins (`AskPin`), not yet sent: they go with the answer. */
  const [pinNotes, setPinNotes] = createSignal(0, { ownedWrite: true });
  /**
   * The member's notes that go with a part's answer (`askReviewNotes.ts`): open on the ask's pages, made in Review on
   * what it brings, and written on its pinned files (`pinned` false: those left out, for the pin's own count).
   */
  const notesFor = (p: Row, pinned = true) => {
    const a = ask();
    // Page reads from before the ask was raised are not taken; the hub rewriting it since (`rev`) changes nothing.
    const since = Number(a?.created_rev ?? 0);
    // What the ask shows as a whole (its blocks, attached pages, pinned files) goes with its first open part only.
    const now = activePartIds(parts());
    const first = firstOpenPart(parts(), (id) => now.has(id));
    return reviewNotes(a, p, { pageNotes: (pg) => openNotesOf(pg, since) ?? 0, blockNotes: (pid) => askNotesFor(props.id, pid).length, pinned: pinned ? pinNotes() : 0, askWide: !first || str(first.id) === str(p.id) });
  };
  // Pages the ask shows but no view of it draws (an attachment not opened): read again when older than the ask.
  createEffect(
    () => (ask() ? ([askPageIds(ask()), Number(ask()!.rev ?? 0)] as const) : null),
    (got) => {
      if (got) revalidatePages(got[0], got[1]);
    },
  );

  // The parts asked now: a follow-up shows under the answer that calls for it, as soon as that answer is picked.
  const staged = (pid: string): Value | null => {
    const p = parts().find((x) => str(x.id) === pid);
    if (!p || p.answer) return null;
    return stagedValue(p, heldOf(props.id, pid), notesFor(p)).value;
  };
  const askedNow = () => activePartIds(parts(), answerable() ? staged : () => null);
  /** The parts the hub asks: by the answers it has, never by what is only picked here. */
  const hubAsked = createMemo(() => activePartIds(parts()));
  /**
   * While an answer given here is on its way and a part with controls of its own stays to be answered (`keepOwn`): the
   * parts asked as it went, and those of them still answerable. Between the answer leaving and the hub's record of it
   * being read, neither the copy nor the record says a follow-up is asked: without this it would leave the page for that
   * moment, and a secret typed in it would be gone.
   */
  type Going = { by: object; asked: ReadonlySet<string>; own: ReadonlySet<string> };
  const [going, setGoing] = createSignal<Going | null>(null, { ownedWrite: true });
  /** Parts just kept by their own controls: no longer answerable, though the record saying so is still to be read. */
  const [keptOwn, setKeptOwn] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  /** Whether the ask as it is drawn takes an answer to a part: any while it is open, late only one of its own controls. */
  const takes = (p: Row) => !p.answer && (answerable() || (member() && lateOwnPart(ask(), p, hubAsked())));
  /**
   * The parts with controls of their own answerable when nothing was settling. One of them answered makes the ask's
   * record be read again, and may close it: until that is in, the others stay on the page with what is typed in them.
   */
  const ownAtRest = createMemo((was: ReadonlySet<string> = new Set()): ReadonlySet<string> => (got.settling() ? was : new Set(parts().filter((p) => isOwnPart(p) && takes(p) && askedNow().has(str(p.id))).map((p) => str(p.id)))));
  const resting = (pid: string) => got.settling() && !isDismissingAsk(props.id) && ownAtRest().has(pid);
  const asked = createMemo(() => {
    const now = askedNow();
    const g = going();
    const held = parts().map((p) => str(p.id)).filter(resting);
    return g || held.length ? new Set([...now, ...(g?.asked ?? []), ...held]) : now;
  });
  /**
   * Whether a part is answered here now: any open one while the ask is; once the ask is answered, only one with controls
   * of its own that the hub asks and nobody answered (it takes such an answer late). Kept through an answer on its way.
   */
  const partLive = (p: Row) => !p.answer && !keptOwn().has(str(p.id)) && (takes(p) || !!going()?.own.has(str(p.id)) || resting(str(p.id)));
  const shown = createMemo(() => parts().filter((p) => asked().has(str(p.id))));
  /**
   * The page is one share to approve, its link's terms drawn from the hub (`CardApprovalPart.tsx`): the ask's context, the
   * hub's own words for the same terms, is left out, and so is a question that is the page's title again. They come back
   * where there are no terms to draw (none kept, or not read), or something else is asked with it.
   */
  const [termsTold, setTermsTold] = createSignal(true, { ownedWrite: true });
  const shareTold = createMemo(() => termsTold() && answerable() && shown().length === 1 && !shown()[0]!.answer && drawsCardApproval(shown()[0]!));
  /** The page is one share answered with a button: the answer and the hub's terms for it, in place of the ask's words
   *  (`answeredTold`: while those terms are to be had). */
  const [answeredTold, setAnsweredTold] = createSignal(true, { ownedWrite: true });
  const shareAnswered = createMemo(() => member() && !open() && shown().length === 1 && !!shareChoiceOf(shown()[0]!) && drawsCardApproval(shown()[0]!));
  // ---- A bundle of proposed settings (`BundleReview.tsx`): its changes under the place each is in, answered together ----
  const bundled = useBundle(ask, shown, project);
  /** The parts as the page lays them out: a bundle's by place. What is sent stays in the order asked (`qs`). */
  const laidOut = createMemo((): readonly Row[] => bundled.bundle()?.laidOut ?? shown());
  /** Each question's number, down the page. */
  const numbers = createMemo(() => new Map(laidOut().length > 1 ? laidOut().map((p, i) => [str(p.id), i + 1] as const) : []));
  const asRead = <T,>(list: readonly T[], id: (x: T) => string): T[] => [...list].sort((a, b) => (numbers().get(id(a)) ?? 0) - (numbers().get(id(b)) ?? 0));
  /** The place a part stands under, and whether it is the first there. */
  const groupOf = (p: Row) => (bundled.grouped() ? bundled.bundle()!.groups.find((g) => g.parts.some((x) => str(x.part.id) === str(p.id))) : undefined);
  const groupHead = (p: Row) => ((g) => (g && str(g.parts[0]!.part.id) === str(p.id) ? g : undefined))(groupOf(p));
  const groupId = (key: string) => `akv-${props.id}-in-${key.replace(/\W+/g, "-")}`;
  const under = (p: Row) => ((g) => (g ? groupId(g.key) : undefined))(groupOf(p));
  /** Under a place's name its cards do not say it again; under none known, each says what the hub calls it. */
  const placing = (p: Row): Placing | undefined => ((s) => (!s ? undefined : s.kind === "unknown" ? "always" : bundled.grouped() ? "headed" : undefined))(bundled.bundle()?.scopes.get(str(p.id)));
  const openParts = createMemo(() => shown().filter((p) => !p.answer));
  // Asked when the ask was first drawn: any other arrived by an answer picked since.
  let firstAsked: Set<string> | null = null;
  createEffect(
    () => (ask() ? asked() : null),
    (now) => {
      if (now && !firstAsked) firstAsked = new Set(now);
    },
  );
  const fresh = (pid: string) => !!firstAsked && !firstAsked.has(pid);
  /** Every open question the bar answers, as it stands. */
  const qs = createMemo((): QState[] => openParts().filter((p) => !isOwnPart(p) && !drawsCardApproval(p)).map((p) => stateOf(props.id, p, notesFor(p))), {
    // The same answers are the same list: a page read again that counts the same notes never redraws the bar's read-back.
    equals: (a, b) => a.length === b.length && a.every((q, i) => sameQ(q, b[i]!)),
  });
  /** The same, as they are read down the page. */
  const qsRead = createMemo(() => (bundled.grouped() ? asRead(qs(), (q) => str(q.part.id)) : qs()));
  const bulk = useBulk(() => props.id, qs);

  // ---- A script approval (N4): every program can be read word for word; "Approve and turn on" is on from the start ----
  // The same proposal is the same card: a new row of the ask (any revision) keeps every block as it was (a block shown
  // whole stays whole), and an answer that is settling (sent, refused, or not sent) keeps the card mounted.
  const script = createMemo(() => (open() && member() ? scriptApproval(ask()) : null), {
    equals: (a, b) => a === b || (!!a && !!b && str(a.part.id) === str(b.part.id) && JSON.stringify(a.routine) === JSON.stringify(b.routine)),
  });
  const scriptPid = () => str(script()?.part.id);
  // Its comment folds to its icon beside Approve and Decline where the bar is narrow, as the answer bar's does.
  const scriptFold = commentFold({ ask: () => props.id, part: scriptPid, can: () => !!script() });
  /** The page's one answer bar is a secret part's: one open secret part and nothing for the page's own bar (it sticks). */
  const soleSecretBar = createMemo(() => {
    const live = openParts().filter(partLive);
    return live.filter((p) => isSecretPart(p)).length === 1 && live.every((p) => (isOwnPart(p) && !isLinkSpendPart(p)) || drawsCardApproval(p)) && !script();
  });
  const places = usePlaces(() => project());
  // The card is drawn afresh when the programs change: a new proposal is shown as it is now.
  const cardKey = createMemo(() => {
    const s = script();
    return s ? programsKey(s.programs) : "";
  });
  const [refused, setRefused] = createSignal("");
  const scriptWhy = () => {
    const pid = scriptPid();
    // `refusalWords` has already said a G14 refusal as ROUTINE_CHANGED (`refusalWords.ts`): matched on those words alone.
    return refused() || (pid ? str(heldOf(props.id, pid).why) : "");
  };

  // ---- Where it was opened from: the list's order, the stepper, J, K and Escape ----
  const where = untrack(() => inboxScopeOf(place()));
  // Never an ask from a thread that started on a channel (ruling 7): it is in no order, so no "3 of 10" counts it. The open
  // integration access requests are, first, as the list has them (`inboxOrder.ts`).
  const order = inboxOrder(m, where);
  const queued = () => openedFromList() === props.id;
  /** Opened in a Review queue session (`reviewQueue.ts`): its bar, its keys and its moving on. Otherwise nothing changes. */
  const rqOn = () => isReviewQueueActive() && queued();
  /** Expanded on its own (`askExpand.ts`): a Quick review's keys over this ask alone, with no queue to move on in. */
  const singleExpanded = () => isAskExpanded(props.id) && !rqOn() && !isPopoutWindow();
  /** Opened from its thread or by its address: nothing around it to step to, and Back leads where it was opened. */
  const alone = () => !queued() && !singleExpanded();
  /** Expanded, it goes back beside the Inbox's list: it came from there, and the window still has room for both. */
  const besideAgain = () => singleExpanded() && expandedFromSplit() && inboxWide();
  /** The thread Snooze puts to sleep from the ask's own row, none while an answer settles: its button, S and the hint read this one. */
  const snoozeThread = () => (open() && !got.settling() && !isLeaving(props.id) ? threadId() : null);
  /** Whether S has a menu to open: a phone's ask has none but in a Quick review's bar and expanded. */
  const snoozes = () => (rqOn() ? open() && !!threadId() : !!snoozeThread() && (singleExpanded() || !phone()));
  /** The Review queue's Snooze, open (by its button, or S), and the menu itself, which S opens with the focus in it. */
  const [rqSnooze, setRqSnooze] = createSignal(false, { ownedWrite: true });
  /** The question the focus is in (its heading too): its options take 1 to 9 and show the keycaps. */
  const [rqFocusPart, setRqFocusPart] = createSignal("", { ownedWrite: true });
  const snoozeMenu = createMenuController<string>();
  /** This view has moved the Review queue on already (answered, snoozed, dismissed, or gone): never twice. */
  let rqAdvanced = false;
  let lastOrder: string[] = [];
  createEffect(
    // Only the ask on screen says where the member is in the list, never one drawn ahead or left.
    () => (parked() ? null : order()),
    (o) => {
      if (o?.includes(props.id)) {
        lastOrder = o;
        rememberQueue(o);
      }
    },
  );
  const pos = () => order().indexOf(props.id);
  // The asks an answer goes on to from here are read and drawn ahead (`askWarm.ts`, `AskPanes.tsx`).
  readyNext(() => props.id, order, queued, parked);
  // In a Quick review, the order `←` and `→` step through: never an ask it already answered, snoozed or dismissed that
  // is still listed for a moment. The bar's Previous and Next read the same order, so they never offer a step that goes nowhere.
  const rqOrder = () => (rqOn() ? order().filter((id) => id === props.id || !isQueueActedOn(id)) : order());
  const rqPos = () => rqOrder().indexOf(props.id);
  /**
   * A draft's edits not sent yet are this page's alone (`data-unsaved`, the outward draft's cards): a way out of the ask
   * asks first, and goes only once they are let go. Asked before anything of the leaving is done, so Keep editing finds
   * the page as it was. Not for an ask that moves on by itself: that one is answered.
   */
  const [leaving, setLeaving] = createSignal<(() => void) | null>(null, { ownedWrite: true });
  const leave = (out: () => void) => {
    if (rootEl?.querySelector("[data-unsaved]")) setLeaving(() => out);
    else out();
  };
  const step = (d: number, sure = false): void => {
    const o = rqOrder();
    const i = o.indexOf(props.id);
    // Answered, and kept on screen for a part of its own: stepping on is what moves the queue on, and counts it.
    const done = i < 0 && d > 0 && rqOn() && state() === "answered";
    if (done && !rqAdvanced) return void rqMoveOn("answered");
    // An ask that has left the order under a Review queue (answered elsewhere, its thread snoozed): Next is the next
    // that waits, so the member is never stranded on it.
    const next = i < 0 ? (rqOn() && d > 0 ? nextReviewAsk(lastOrder, props.id, o) : null) : o[i + d];
    // A sibling stepped to in place: Back from it returns to the list, never through the asks stepped past.
    if (next) {
      if (!sure) return leave(() => step(d, true));
      handOff(rootEl, d > 0 ? "next" : "previous", { sideways: rqOn() });
      return void openAsk(next, { replace: true });
    }
    // Counted already, and kept on screen for the project its yes makes (`landIn`): the last one, Next ends the queue at
    // once, as it goes on to another from any other. Left, the project is no longer gone to (`setupPush.ts`).
    if (done) {
      completeReviewQueue();
      leaveLast("answered");
    }
  };
  const needs = () => inboxPlace(inboxScopeOf(place()));
  /** This ask is still the one on screen, at its own address, and this view still draws it (one left and opened again
   *  is another view: the one left never moves the member). */
  let gone = false;
  onCleanup(() => (gone = true));
  // Left, it is drawn a moment longer out of sight, and never comes back: opened again, the ask is another view.
  createEffect(parked, (away, was) => void (away && was === false && (gone = true)));
  const onThisAsk = () => {
    if (gone) return false;
    const s = untrack(place).screen;
    return s.kind === "needs" && s.ask === props.id;
  };
  /** Where Escape goes from the expanded ask: the list for one opened from it, else the screen it was opened from. */
  const back = () => (queued() ? backToList() : goBack(needs()));
  /** Close and Escape, and the Quick review's own exit: back to the list. */
  const closeToList = () => leave(() => backToList());
  const exitQueue = () =>
    leave(() => {
      exitReviewQueue();
      backToList();
    });
  /** After Expand or its way back took the button pressed with it: the focus on `sel`, else the title, never lost. */
  // The last press has it: one still waiting for its frame is dropped, and so is the title's own wait as the ask opened.
  let focusFrame = 0;
  let titleWaits = true;
  const keepFocus = (sel?: string) => {
    titleWaits = false;
    cancelAnimationFrame(focusFrame);
    focusFrame = requestAnimationFrame(() => {
      const at = document.activeElement;
      if (gone || (at && at !== document.body)) return;
      ((sel ? rootEl?.querySelector<HTMLElement>(sel) : null) ?? document.getElementById(hid))?.focus({ preventScroll: true });
    });
  };
  const expand = () => {
    expandAsk(props.id, { fromSplit: true });
    keepFocus();
  };
  const showBeside = () => {
    collapseExpandedAsk();
    keepFocus(".akv-exp");
  };
  /**
   * Out of the expanded ask: beside the list again, else where it was opened from. Left, it stays expanded until the
   * screen has changed (`App.tsx` ends it then), so its row never drops while the next screen is on its way; a second
   * press meanwhile goes no further back.
   */
  const leaveExpanded = () => (besideAgain() ? showBeside() : leaveAlone());
  /** Back where it was opened from, by Escape: from the expanded ask, or one opened from its thread or by its address. */
  const leaveAlone = () =>
    leave(() => {
      if (onThisAsk()) back();
    });
  /** A crumb pressed. The Inbox an ask was opened from is gone back to as the ask's own ways out do (its row takes the keyboard). */
  const goUp = (c: Crumb) =>
    leave(() => {
      if (queued() && c.to && hashOf(c.to) === hashOf(listPlace())) return backToList();
      climb(c);
    });
  /** The thread that raised it stands right above it: the line under the title need not say it again. */
  const underThread = createMemo(() => !!threadId() && trailThread() === threadId());

  whileShown(parked, () => {
    // A modal over this view (an HtmlView full screen, a sheet, a dialog) has the keys: J, K, A and Escape are its,
    // whether focus went into it or not. One that holds this view is not over it.
    const modalOver = () => {
      const own = rootEl;
      return [...document.querySelectorAll<HTMLElement>('[aria-modal="true"], dialog[open]')].some(
        (d) => d.getClientRects().length > 0 && !(own && d.contains(own)),
      );
    };
    // ---- The Review queue's keys (`reviewQueue.ts`): only in a session; each one presses, picks or focuses what the ask
    // already draws, so its own gates hold (the press guard, an unseen update, a secret, a pinned file's Compare). ----
    const own = () => rootEl;
    /** 1 to 9: the option of that number on the question focused, else the one marked for the keys. Never a send. */
    const pickOption = (e: KeyboardEvent, root: HTMLElement, t: HTMLElement | null, n: number): boolean => {
      // The questions the answer bar answers: never a secret's, a sign-in's or a spend's own controls.
      const ours = new Set(qs().map((q) => str(q.part.id)));
      const here = t?.closest?.<HTMLElement>(".akq[data-part]");
      const sec = here && root.contains(here) && ours.has(here.dataset.part ?? "") && here.querySelector("fieldset.aop") ? here : root.querySelector<HTMLElement>(".akq[data-rq-opt-target]");
      const set = sec && ours.has(sec.dataset.part ?? "") ? sec.querySelector<HTMLFieldSetElement>("fieldset.aop") : null;
      if (!set || set.disabled) return false;
      e.preventDefault();
      // Its rows wherever Options lays them out (a column of their own, `.aop-list`, inside the fieldset).
      const input = rqOptionInputs(set)[n - 1];
      // A radio already picked stays picked; a checkbox turns over.
      if (input && !(input.type === "radio" && input.checked)) input.click();
      return true;
    };
    /** Enter: the ask's own filled button, as A presses it, after every gate a press of it would meet. */
    const pressPrimary = (e: KeyboardEvent, root: HTMLElement): boolean => {
      // Updated by its asker and not looked at yet: the changes are shown, and nothing goes.
      if (waiting()) {
        e.preventDefault();
        showChanges();
        return true;
      }
      // An ask that came by itself (the next after an answer) takes a key only once it had been in place a while.
      if (!pressCounts(`ask:${props.id}`, pressTime(e))) {
        e.preventDefault();
        return true;
      }
      // A secret part: the focus goes where it is answered, never a send.
      if (focusSecretIn(root)) {
        e.preventDefault();
        return true;
      }
      // What changes? open (a pinned file's, or a page ask's bar): the caret goes in it, never a send (bugs/triage #41004).
      if (focusOpenRequest(root)) {
        e.preventDefault();
        return true;
      }
      // No filled button (a sign-in, a spend, a private value answered by its own controls): nothing to press.
      const pri = root.querySelector<HTMLButtonElement>(PRIMARY);
      if (!pri || pri.disabled) return false;
      e.preventDefault();
      if (busy() || uploading() || dictating()) return true;
      pri.focus({ preventScroll: true });
      pri.click();
      return true;
    };
    /**
     * Whether the key was pressed in something matching `sel`, through any shadow root on the way (`composedPath`), up to
     * this view's own root: the shell around it never counts.
     */
    const pressedIn = (e: KeyboardEvent, sel: string) => {
      const path = e.composedPath?.() ?? [];
      const root = own();
      const at = root ? path.indexOf(root) : -1;
      return (at >= 0 ? path.slice(0, at) : path).some((n) => n instanceof Element && n.matches(sel));
    };
    const queueKey = (e: KeyboardEvent, t: HTMLElement | null): boolean => {
      const root = own();
      if (!root) return false;
      // Snooze open: its keys are its own, wherever the focus is; Escape closes it, never the session.
      if (rqSnooze()) {
        if (e.key === "Escape") {
          e.preventDefault();
          snoozeMenu.close();
          setRqSnooze(false);
        }
        return true;
      }
      const act = classifyReviewQueueKey({
        key: e.key,
        repeat: e.repeat,
        shift: e.shiftKey,
        popup: pressedIn(e, RQ_POPUPS),
        control: pressedIn(e, RQ_CONTROLS),
        arrows: pressedIn(e, RQ_ARROWS),
        rtl: getComputedStyle(root).direction === "rtl",
        answerable: answerable(),
        snoozable: snoozes(),
        single: singleExpanded() || alone(),
      });
      if (!act) return false;
      if (act.do === "exit" && singleExpanded()) {
        e.preventDefault();
        leaveExpanded();
        return true;
      }
      // Opened from its thread, or by its address: Escape goes back where it was opened, as its trail does.
      if (act.do === "exit" && alone()) {
        e.preventDefault();
        leaveAlone();
        return true;
      }
      switch (act.do) {
        case "exit":
          e.preventDefault();
          exitQueue();
          return true;
        case "step":
          e.preventDefault();
          step(act.by);
          return true;
        case "option":
          return pickOption(e, root, t, act.n);
        case "primary":
          return pressPrimary(e, root);
        case "snooze":
          // Opened with the focus on its first preset: the arrows and Enter pick one, as on its button.
          e.preventDefault();
          setRqSnooze(true);
          void snoozeMenu.open({ focus: "first" });
          return true;
        case "note": {
          // Never typed into the field it opens: the key only takes the focus there.
          e.preventDefault();
          // Never a secret's own field (its value in words): N is for a comment.
          const fields = [...root.querySelectorAll<HTMLTextAreaElement>(".akb textarea, .akq textarea")].filter((f) => !f.closest(".um-secret-wrap, .um-secret-wf"));
          const field = fields.find((f) => !!f.closest(".akb")) ?? fields[0];
          // Folded to its icon on a narrow bar (`commentFold.ts`): the icon opens it, the caret in it. Only while the field
          // is away: an opened one is focused as it is, never folded shut by its own icon.
          const row = field?.closest<HTMLElement>(".akb-row[data-fold]");
          const cm = row?.querySelector<HTMLButtonElement>(":scope > .akb-acts > .akb-cm") ?? field?.closest(".akq")?.querySelector<HTMLButtonElement>(".abn-cm");
          if (field && cm && cm.getClientRects().length > 0 && field.getClientRects().length === 0) cm.click();
          field?.scrollIntoView({ block: "nearest" });
          field?.focus({ preventScroll: true });
          return true;
        }
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented) return;
      const t = (e.composedPath?.()[0] ?? e.target) as HTMLElement | null;
      // A field has its keys. An option clicked keeps the focus on its radio or checkbox, which is no field: but for Answer
      // in words, after which what is typed is meant for the answer, never a key of the ask's.
      if (t && (t.isContentEditable || t.matches?.("textarea, select, input:not(.aop-o > input)") || (t instanceof HTMLInputElement && t.value === WORDS))) return;
      // A menu, a dialog, a listbox or a combobox has its keys, anywhere on the key's way, through any shadow root.
      if (inPath(e, RQ_POPUPS)) return;
      // What a selection offers stands outside this view: A or Enter on its Attach is never this ask's answer.
      if (inPath(e, ".slm")) return;
      // A toast or the announcer has its own Escape (as PinFrame and full screen leave it), whatever is under it.
      if (inPath(e, KEEP_LIVE)) return;
      // Every ask open here has the keys, however it was opened (owner, 30 Dec 2026); a window of its own has none.
      const single = singleExpanded();
      if (isPopoutWindow()) return;
      if (modalOver()) return;
      // A pinned file in the column has its own keys (a sheet's grid, a document's text): in a Quick review none of the
      // queue's, J, K or A is taken from it, and nothing is prevented. An Escape it left alone (nothing open in it to
      // close) leaves the session, as the bar's Esc says.
      if (rqOn() && e.key !== "Escape" && pressedIn(e, RQ_OWN_KEYS)) return;
      if (rqOn() && queueKey(e, t)) return;
      if (single) {
        if (e.key !== "Escape" && pressedIn(e, RQ_OWN_KEYS)) return;
        // J and K step nowhere: the ask stands alone.
        if (queueKey(e, t) || /^[jk]$/i.test(e.key)) return;
      }
      if (!rqOn() && !single) {
        // Beside the list, or in its place: a Quick review's keys, over the list's own order. A pinned file's are its own.
        if (e.key !== "Escape" && pressedIn(e, RQ_OWN_KEYS)) return;
        if (queueKey(e, t)) return;
      }
      const k = e.key.toLowerCase();
      if (k === "a" && (pressedIn(e, RQ_OWN_KEYS) || pressedIn(e, RQ_COMPOSITES))) {
        // A in a pinned file or a widget of its own (a grid, a tree, a toolbar): the widget's key, never an answer.
        return;
      } else if (k === "a" && !e.repeat && answerable() && focusSecretIn(own() ?? document)) {
        // A on a secret part: the focus to where it is answered, never a send.
        e.preventDefault();
      } else if (k === "a" && !e.repeat && answerable() && focusOpenRequest(own())) {
        // A with What changes? open (after Undo too): the caret in it, never the request sent again.
        e.preventDefault();
      } else if (k === "a" && !e.repeat && answerable()) {
        // A: the answer bar's filled button, or a pinned file's in its place, as the list's A presses a tick (a script
        // approval's "Approve and turn on" too).
        const pri = own()?.querySelector<HTMLButtonElement>(PRIMARY);
        if (!pri || pri.disabled) return;
        e.preventDefault();
        pri.focus({ preventScroll: true });
        pri.click();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  let rootEl: HTMLDivElement | undefined;
  /** What is read: the ask's body, or the page it brings. The answer bar stands outside it. */
  let bodyEl: HTMLDivElement | undefined;
  // A mic in this ask records or writes down: its answer, approve and decline wait (A pressed, a click), so nothing
  // goes from under a recording. The cite box's mic too, drawn outside this view: the answer would step on to the next
  // ask, and the comment being spoken go with this one.
  const dictating = () => dictatingIn(rootEl) || dictatingIn(document.querySelector(".slm"));
  // The question the focus moves into (a heading focused by the Ledger's jump, an option, its comment), in a Quick review
  // or on an ask expanded:
  // the keycaps and 1 to 9 follow it. Focus gone from the view's questions: back to the first.
  onSettled(() => {
    const root = rootEl;
    if (!root) return;
    const partOf = (n: EventTarget | null) => {
      const sec = n instanceof Element ? n.closest<HTMLElement>(".akq[data-part]") : null;
      return sec && root.contains(sec) ? (sec.dataset.part ?? "") : "";
    };
    const into = (e: FocusEvent) => {
      if (!isPopoutWindow()) setRqFocusPart(partOf(e.target));
    };
    const out = (e: FocusEvent) => {
      if (!(e.relatedTarget instanceof Node && root.contains(e.relatedTarget))) setRqFocusPart("");
    };
    root.addEventListener("focusin", into);
    root.addEventListener("focusout", out);
    return () => {
      root.removeEventListener("focusin", into);
      root.removeEventListener("focusout", out);
    };
  });
  // The thread's draft when that thread takes messages, else nowhere (a task thread, helper or routine run only views).
  const target = createMemo(() => {
    const t = src.thread();
    const r = src.role();
    return canMessageThread(t, r && str(r.id) === str(t?.role) ? r : undefined) ? str(t?.id) || null : null;
  });
  // Notes on what the ask brings: with its first open part's answer; closed, on its thread's draft where that thread
  // takes messages, else nowhere (only viewed).
  const noteTo = createMemo((): Sink | string | null => {
    const first = str(openParts()[0]?.id);
    if (answerable() && first) return { kind: "ask", ask: props.id, part: first };
    return target();
  });

  // It comes to rest as it is first in sight, before it is painted (`kit/handoff.ts`).
  let drawnOnce = false;
  createEffect(
    () => !!ask() && !parked(),
    (has) => {
      if (!has || drawnOnce) return;
      drawnOnce = true;
      if (handingOver()) queueMicrotask(() => !gone && arriveFrom(rootEl));
    },
  );

  const hid = `akv-${props.id}-h`;
  // Opened, the ask's title takes the focus (once), with no ring: Tab starts inside the ask.
  let focused = false;
  let firstTry = true;
  const takeTitle = (): void => {
    if (gone || !titleWaits || !focused) return;
    const at = document.activeElement;
    const h = document.getElementById(hid);
    if (firstTry) {
      firstTry = false;
      // Never taken from a control of this ask the member already reached (More, opening its menu), nor from a
      // menu or window open over it: that would close what they just opened.
      // One closing (its exit still drawn) holds nothing: the focus it leaves is this title's.
      if (at instanceof Element && (rootEl?.contains(at) || at.closest("[role=menu]:not([data-ending-style]), [role=dialog]:not([data-ending-style])"))) return void (titleWaits = false);
      h?.focus({ preventScroll: true });
    } else if (h && at !== h && (!at || at === document.body)) h.focus({ preventScroll: true });
  };
  // Given in the step that shows it. It can be lost with nothing to say so (the title drawn again as the screen settles, a
  // menu that closed after it), so it is looked at a few times more, and only where the focus is nowhere: one the member
  // moved elsewhere is theirs. While the app's frame is inert (the first sync's screen over a page just loaded, the App
  // lock) it can take none: given as that is lifted.
  createEffect(
    () => !!ask() && !parked(),
    (on) => {
      if (!on || focused) return;
      focused = true;
      queueMicrotask(takeTitle);
      const looks = [0, 120, 400, 1000, 1500].map((ms) => setTimeout(takeTitle, ms));
      let lifted: MutationObserver | undefined;
      queueMicrotask(() => {
        const held = gone ? null : document.getElementById(hid)?.closest("[inert]");
        if (!held) return;
        lifted = new MutationObserver(() => {
          if (held.hasAttribute("inert")) return;
          lifted?.disconnect();
          takeTitle();
        });
        lifted.observe(held, { attributes: true, attributeFilter: ["inert"] });
      });
      return () => {
        for (const l of looks) clearTimeout(l);
        lifted?.disconnect();
      };
    },
  );

  // ---- Jumping to a question: to the top of the ask, its heading focused, a band behind it for a second ----
  const jump = (pid: string, by: "pointer" | "key") => {
    const h = document.getElementById(`akv-${props.id}-${pid}-h`);
    if (!h) return;
    const still = lessMotion();
    h.scrollIntoView({ block: "start", behavior: still ? "instant" : "smooth" });
    h.focus({ preventScroll: true });
    if (by === "pointer") {
      h.classList.remove("akq-here");
      void h.offsetWidth;
      h.classList.add("akq-here");
      setTimeout(() => h.classList.remove("akq-here"), 1000);
    }
  };

  // Show changes: the ask as its asker has it now, its changes listed, and a press waits again (what was under the
  // pointer may have moved).
  const showChanges = () => {
    setKept(() => live());
    setChangesOpen(true);
    moved([`ask:${props.id}`]);
    // Shown is looked at (S3b): once the rewritten parts are drawn, their answers go with the revision read now.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        for (const p of untrack(parts)) {
          const pid = str(p.id);
          const rev = Number(p.updated_rev ?? 0);
          // Marked or not yet (a rewrite that landed while the part was drawn nowhere): what is drawn now is read.
          if (heldOf(props.id, pid).changed || unseenSince(props.id, pid, rev) !== undefined) dismissChanged(props.id, pid, rev);
        }
      }),
    );
  };
  /** The update not looked at yet rewrote this very part, not only something else on the ask. */
  const rewroteUnseen = (pid: string): boolean => {
    const rev = (a: Row | undefined) => Number(((a?.parts as Row[] | undefined) ?? []).find((p) => str(p.id) === pid)?.updated_rev ?? 0);
    return rev(live()) > rev(kept());
  };
  // Home has no Hive: an asker with no role there is the assistant, as its thread's card says it.
  const updater = () => cap(str(src.role()?.name)) || (project() ? "Hive" : t("asks.dis.assistant"));

  /**
   * A part answered by its own controls (a private value, a sign-in) holds as the answer bar does: while its asker's
   * update waits, the press shows it and sends nothing; just after, or after the ask opened by itself, a press waits.
   * `value`: what the press answers `p` with; one that cannot be taken back waits longer (`recall.ts`), as does one its part says
   * is `final`.
   */
  const ownSend = (p: Row, e?: Event, value?: { kind: string; options?: string[] }, final = false): boolean => {
    // Answered already, a part of its own is still taken (`partLive`); so is one pressed while an earlier answer is on its
    // way, which `ensureActive` waits for.
    if (!answerable() && !(member() && (going() || state() === "answered" || (got.settling() && ownAtRest().size > 0)))) return false;
    if (waiting()) {
      showChanges();
      return false;
    }
    return (waitsLonger(p, value, final) ? pressSettled : pressCounts)(`ask:${props.id}`, e instanceof MouseEvent ? clickStart(e) : pressTime(e));
  };

  // ---- Sending ----
  const [busy, setBusy] = createSignal(false);
  const [faults, setFaults] = createSignal<Readonly<Record<string, Missing>>>({});
  // The one change that kept the others from being made (`stopped.ts`): gone to once it is drawn to be answered again,
  // whichever screen the answers were sent from.
  createEffect(
    () => ((pid) => (pid && !parked() && answerable() && !busy() && openParts().some((p) => str(p.id) === pid) ? pid : null))(stoppedIn(props.id)),
    (pid) => {
      if (!pid) return;
      stopSeen(props.id);
      requestAnimationFrame(() => requestAnimationFrame(() => !gone && jump(pid, "pointer")));
    },
  );
  /** A file is still on its way up for a question answered by its files: Send waits for it (`rowAnswer.ts` alike). A
   * question answered in words instead, or skipped, sends no file, so one still going there holds nothing back. */
  // Nor while a comment's file is going up: it goes with its answer, whatever answers the question.
  const uploading = () => qs().some((q) => !q.skipped && ((!q.words && q.uploading > 0) || q.noteUploading > 0));

  // ---- Why an answer sent here was not taken, and the page kept where it was read (`keepPlace.ts`) ----
  const heldWhy = (q: QState) => str(heldOf(props.id, str(q.part.id)).why);
  /** The bar's own reason: the one question's, or the one several were refused for together, which none of them repeats. */
  const barWhy = createMemo((): string => {
    if (refused()) return refused();
    const why = qs().map(heldWhy);
    return why.length === 1 ? why[0]! : (why.find((w, i) => w && why.indexOf(w) !== i) ?? "");
  });
  /** The bar's reason where two questions or more were refused for it: said there once. A question refused alone, with
   *  others still open beside it, says it too, or nothing would tell which one it was. */
  const barSaysFor = createMemo((): string => {
    const why = barWhy();
    return why && qs().filter((q) => heldWhy(q) === why).length > 1 ? why : "";
  });
  /** Where the page is read, and the button pressed, while an answer sent here is on its way; null once it has ended. */
  let sentFrom: ReturnType<typeof placeOf> | null = null;
  /** That answer was a pinned file's Approve or Request changes, whose buttons stand in no bar that says why (`AskPin.tsx`). */
  let sentOnPin = false;
  /** Whether What changes? opens again with a pinned file's refused request, and says why itself: words went with it, and no notes (`AskPin.tsx`, `recallRequest`). */
  const reopensRequest = (verdict: string | undefined, part: string) => verdict === "no" && !!rememberedRequest(props.id, part) && pinNotes() + notesFor(qs()[0]!.part, false) <= 0;
  /** No refusal of that answer is to come (nothing went, it was taken, or Undo took it back): its place is let go. */
  const dropPlace = (of = sentFrom) => {
    of?.stop();
    if (sentFrom === of) sentFrom = null;
  };
  let letPlaceGo: (() => void) | undefined;
  onCleanup(() => {
    sentFrom?.stop();
    letPlaceGo?.();
  });
  // Left, it stands out of sight a moment longer: what moves there is not the member's reading. Where it was read is kept
  // for the answer on its way (`settleLater`).
  createEffect(parked, (away, was) => {
    if (!away || was !== false) return;
    sentFrom?.stop();
    letPlaceGo?.();
  });
  const stayAt = (at: Place) => {
    letPlaceGo?.();
    if (!gone && rootEl) letPlaceGo = keepPlace(rootEl, at);
  };
  // Refused with the page still here. One change that stopped the others is gone to instead (above).
  createEffect(
    () => (busy() ? "" : barWhy() || (qs().map(heldWhy).find(Boolean) ?? "")),
    (why) => {
      const from = sentFrom;
      if (!why || !from) return;
      dropPlace();
      // A page the ask brings, opened meanwhile, has the screen: it is no place of the ask's to go back to.
      if (why !== THIS_STOPPED() && !untrack(page)) stayAt(from);
    },
  );
  // Brought back by a refusal, the ask is drawn where it was read, and the focus is the answer's, not the title's.
  // One made ready before it was refused is drawn already: read as it is shown.
  createEffect(
    () => !!ask() && !parked(),
    (has) => {
      const at = has ? cameBackAt(props.id) : null;
      if (!at) return;
      titleWaits = false;
      queueMicrotask(() => stayAt(at));
    },
  );
  const title = () => str(ask()?.title);

  /** Notes each part had when its answer was sent, read before they are cleared: a review's toast counts them. */
  let notesSent = new Map<string, number>();
  /**
   * What the toast says about this answer (`askToast.ts`): the ask's kind by the parts answered now and their values,
   * its thread and project by name, and every part shown with whether it is answered, for a multi-part ask answered
   * in part (its arc and checklist).
   */
  const aboutNow = (taken: Array<{ ask: string; part: string }>, approve: boolean, values: Readonly<Record<string, Row | null | undefined>>) => {
    const a = ask();
    const sent = new Set(taken.map((x) => x.part));
    const pid = (p: Row) => str(p.id);
    const projectId = a ? m.projectOf(a) || null : null;
    const projectName = projectId ? str(m.projects().find((x) => str(x.id) === projectId)?.name) || undefined : t("asks.home");
    const spec0 = taken.length === 1 ? spec(parts().find((p) => pid(p) === taken[0]!.part) ?? {}) : {};
    return aboutAsk(
      { ...(a ?? {}), id: props.id, title: title(), project: projectId },
      taken.flatMap((x) => {
        const part = parts().find((p) => pid(p) === x.part);
        return part ? [{ part, value: values[x.part] ?? null }] : [];
      }),
      {
        approve,
        threadTitle: str(src.thread()?.title) || undefined,
        projectName,
        parts: laidOut().map((p) => ({ label: bundled.labelOf(p)?.text ?? headingOf(p), done: !!p.answer || sent.has(pid(p)), required: p.required !== false })),
        noteCount: taken.reduce((n, x) => n + (notesSent.get(x.part) ?? 0), 0),
        secretScope: str(spec0.scope) === "workspace" ? t("asks.workspace") : projectName,
      },
    );
  };

  /**
   * No ask comes after this one: back to the list. Where it was the last that waited, the list says All clear
   * (`cleared.ts`). A phone's own slide back shows the ask leaving; elsewhere it leaves by what was done to it.
   */
  // `gone`: asks that leave with it (the others of a thread just snoozed): they wait no more, though listed for a moment.
  const leaveLast = (verb: QueueAction, gone: ReadonlySet<string> = new Set()) => {
    leftAsk(where, order().filter((id) => id !== props.id && !gone.has(id) && !isQueueActedOn(id)).length);
    if (!phone()) handOff(rootEl, verb);
    backToList();
  };

  /**
   * After an answer taken whole, or sent at once and drawn ahead of the hub: the toast, and from the list's order the
   * next ask that waits (one above it too, after the last), or the list once none does. `own`: a part answered by its own
   * controls (a secret saved, a pre-flight approval), which lets go of what was typed in it. Says what the toast was about
   * and where the screen went: the next ask, the list (`null`),
   * or nowhere (`undefined`). `rqSessionId`: the Quick review session the answer was sent in (read by `submit` before
   * any wait), so an answer that lands after the member stepped on (`←`, `→`, which open a sibling in place and so leave
   * this ask no longer the list's) still counts in that session, and never in one started since. `push`: the yes makes a
   * project, whose Project setup discussion is next (`setupPush.ts`): counted, and the screen waits here for it. `done`:
   * carried out somewhere else already, so no Undo is offered.
   */
  const after = (taken: Array<{ ask: string; part: string }>, approve: boolean, values: Readonly<Record<string, Row | null | undefined>> = {}, own = false, rqSessionId: number | null = null, push: SetupPush | null = null, done = false): { about: About; went: string | null | undefined } => {
    const about = [{ ...aboutNow(taken, approve, values), ...(done ? { recallable: false } : {}) }];
    // Kept by its own controls: nothing typed in it is left to hold on the page (`going`).
    if (own) for (const x of taken) dropOwn(x.part);
    const fromList = queued();
    const sameRqSession = rqSessionId !== null && isReviewQueueActive() && reviewQueue()?.id === rqSessionId;
    showToast({ text: toastText(about), taken, asks: [props.id], reopen: fromList || sameRqSession ? props.id : null, ticks: false }, about);
    return goOn(about[0]!, new Set(taken.map((x) => x.part)), values, rqSessionId, push);
  };

  /** `after`, once what was done is said: where the screen goes from here. `sent`: the parts just answered. */
  const goOn = (about: About, sent: ReadonlySet<string>, values: Readonly<Record<string, Row | null | undefined>>, rqSessionId: number | null, push: SetupPush | null): { about: About; went: string | null | undefined } => {
    const fromList = queued();
    const sameRqSession = rqSessionId !== null && isReviewQueueActive() && reviewQueue()?.id === rqSessionId;
    const said = { about, went: undefined as string | null | undefined };
    if (push) {
      if ((sameRqSession || (fromList && isReviewQueueActive())) && !rqAdvanced) {
        rqAdvanced = true;
        recordQueueAction("answered", props.id);
      }
      return said;
    }
    if (!fromList && !sameRqSession) return said;
    // A required part still open, or one answered by its own controls (a secret, a sign-in), required or not: it stays.
    // Asked under what was just sent: a verdict pressed was never picked on the page, and may bring a part in.
    const askedAfter = activePartIds(parts(), (pid) => (values[pid] as Value | null | undefined) ?? staged(pid));
    if (parts().some((p) => !p.answer && askedAfter.has(str(p.id)) && !sent.has(str(p.id)) && (p.required !== false || isOwnPart(p)))) return said;
    // The answer landed after the member left this ask (the list, another ask, a sibling stepped to, anywhere): they stay
    // where they went. In the Quick review it was sent in it still counts as answered, once (never again as it leaves the order).
    if (!onThisAsk() || !fromList) {
      if ((sameRqSession || (fromList && isReviewQueueActive())) && !rqAdvanced) {
        rqAdvanced = true;
        recordQueueAction("answered", props.id);
      }
      return said;
    }
    // Its answer still on its way, it waits in no list from this step on, whenever the copy says so (`leaving.ts`).
    leaveAtOnce(props.id);
    // In a Review queue: counted, then the next that waits (one stepped past too), or Queue cleared.
    if (isReviewQueueActive()) return { ...said, went: rqMoveOn("answered") };
    // Expanded on its own: back to the list, never on into another ask.
    if (singleExpanded()) {
      leaveLast("answered");
      return { ...said, went: null };
    }
    const next = nextOpen(lastOrder, props.id, order());
    if (next) {
      // It came under the hand by the member's own answer: the next press counts at once, but for the bounce of this one.
      advanced([`ask:${next}`]);
      handOff(rootEl, "answered");
      openAsk(next, { replace: true });
    } else leaveLast("answered");
    return { ...said, went: next ?? null };
  };

  /**
   * Into the project a yes made (`setupPush.ts`). When it could not go there and this ask is still on screen, the Quick
   * review it was answered in moves on, as from any other answer: never left on an ask already done.
   */
  const landIn = async (push: SetupPush | null, rqSessionId: number | null) => {
    if (!push || (await push.land()) || !onThisAsk()) return;
    if (rqSessionId === null || !isReviewQueueActive() || reviewQueue()?.id !== rqSessionId) return;
    rqAdvanced = false;
    // Counted as it was answered; it is that answer it leaves by.
    rqMoveOn(null, undefined, "answered");
  };

  /**
   * An answer sent at once ends: taken, nothing more is drawn. Not taken (all of it, or a part of an ask answered part
   * by part), what was not taken leaves the toast (`unsay`), and why is kept on each part (`held.ts`); the copy brings
   * the ask back. While the screen is still where the answer moved it (the next ask, the list), the ask opens again
   * where it was read (`keepPlace.ts`), for the member to finish; moved on since by the member, it stays there. On
   * screen, the ask says why in its own bar, so no toast says it again over its header; anywhere else, and for an ask
   * closed meanwhile (it has no bar), the fault is said in the toast, with View.
   */
  const settleLater = (id: string, token: AtOnce, taken: Array<{ ask: string; part: string }>, settle: Promise<Settled>, said: { about: About; went: string | null | undefined }, push: SetupPush | null = null, rqSessionId: number | null = null, own = false) => {
    const from = own ? null : sentFrom;
    // Nothing on the ask's page says why: a part's own controls drawn anew, and a pinned file's but for What changes?.
    const unsaid = own || sentOnPin;
    // However it ends, even by a throw, the ask takes a press again: only this send's own hold is let go (`endAtOnce`).
    void settle
      .then((s) => {
        const fault = s.ok ? undefined : faultKindOf(s.why);
        // Taken, taken back, or the ask closed meanwhile (no bar to say why in): no place to keep.
        if (s.ok || s.undone || fault === "conflict") dropPlace(from);
        if (s.ok) return void landIn(push, rqSessionId);
        // It waits again. Never counted in a Quick review as answered: refused, or taken back by Undo before it went.
        endAtOnce(id, token);
        stay(id, token);
        // Taken back, and answered again since: how the ask stands, here and in the Quick review, is the newer answer's.
        if (token.over) {
          dropPlace(from);
          return void unsay(taken, s.taken);
        }
        unrecordQueueAction(id);
        // Still here (another part of the ask was open): answered by its own controls, the part is answerable again.
        setKeptOwn((was) => new Set([...was].filter((x) => !taken.some((t) => t.part === x))));
        // The screen waited here for the project: the queue moves on from this ask once it is answered again.
        if (push) rqAdvanced = false;
        unsay(taken, s.taken);
        // Stopped by the member's own Undo: nothing went wrong, and the Undo says how it went.
        if (s.undone) return;
        const sc = untrack(place).screen;
        const on = sc.kind === "needs" ? (sc.ask ?? null) : undefined;
        const comesBack = said.went !== undefined && on === said.went;
        const say = () => sayFault({ text: s.why, taken: [], asks: [], reopen: null, ticks: false, tone: "fault", fault }, [said.about]);
        // Still here, its bar says why, or the part's own controls do; but not under a page the ask brings, open over it.
        if (!comesBack) return void ((fault === "conflict" || on !== id || (unsaid && !own) || untrack(page)) && say());
        // A file someone else changed opens it in Compare, over all of it.
        const compares = comparesNext(id);
        const told = fault === "conflict" || unsaid || compares;
        if (told) say();
        // It comes back under the pointer, not by the member's hand: a press waits a moment before it counts there.
        moved([`ask:${id}`]);
        // One change that stopped the others is gone to instead (`stopped.ts`).
        const goesTo = untrack(() => stoppedIn(id));
        let back = false;
        openAsk(id, {
          taken: () => {
            back = true;
            if (goesTo === null && from && !compares) comesBackAt(id, from);
          },
        });
        // Held where the member is (words not saved yet in a file open there): it does not come back by itself, so the
        // toast says why.
        if (!back && !told) say();
      })
      .finally(() => {
        endAtOnce(id, token);
        stay(id, token);
      });
  };

  /**
   * The Review queue moves on from this ask, answered, snoozed or dismissed here: counted, then the next ask that waits
   * (after it in the order, else one stepped past), or the list with Queue cleared. `gone`: asks leaving with it (the
   * other asks of a thread just snoozed). Says where it went.
   */
  // `kind` null: the ask left with nothing done here to count (withdrawn by its asker, its thread snoozed elsewhere):
  // the queue moves on all the same. Once per view: an ask never advances the queue or counts twice. `hand`: what the
  // member did to it here; null when it left by itself, or by another's hand: nothing is shown leaving, and nothing was
  // cleared (Quick review complete, never All clear).
  const rqMoveOn = (kind: QueueAction | null, gone: ReadonlySet<string> = new Set(), hand: QueueAction | null = kind): string | null => {
    if (rqAdvanced) return null;
    rqAdvanced = true;
    if (kind) recordQueueAction(kind, props.id);
    const next = nextReviewAsk(lastOrder, props.id, order().filter((id) => !gone.has(id)));
    if (next) {
      // Brought by what the member did here, the next press counts at once; the ask gone by itself, a press waits a while.
      (hand ? advanced : moved)([`ask:${next}`]);
      if (hand) handOff(rootEl, hand);
      openAsk(next, { replace: true });
    } else {
      completeReviewQueue({ remote: !hand });
      if (hand) leaveLast(hand, gone);
      else backToList();
    }
    return next;
  };
  /** Snoozed from the Review queue's bar: its thread sleeps, and every ask of that thread leaves the queue with it. */
  const rqSnoozed = () => {
    if (!rqOn() || !onThisAsk()) return;
    const th = threadId();
    rqMoveOn("snoozed", new Set(th ? m.asks().filter((a) => str(a.thread) === th).map((a) => str(a.id)) : []));
  };

  /** Snoozed from the expanded ask's title row: back to the list it was opened from, else to where it was opened. */
  const singleSnoozed = () => {
    if (!onThisAsk()) return;
    const th = threadId();
    if (!queued()) return void goBack(needs());
    leaveLast("snoozed", new Set(m.asks().filter((a) => str(a.thread) === th).map((a) => str(a.id))));
  };

  /**
   * Snoozed from its own button beside the Inbox's list: every ask of its thread leaves the list with it, so the next one
   * after them opens, or the list alone after the last, as after an answer. One not opened from the list (by its address)
   * stays, as it does answered; so does one that had left the list already (opened from Snoozed, given another time).
   * A Quick review has the ask alone, with no such button (`App.tsx`): should one ever be pressed in it, it is the bar's.
   */
  const snoozedBeside = () => {
    if (rqOn()) return void rqSnoozed();
    if (!onThisAsk() || !queued() || !lastOrder.includes(props.id)) return;
    const th = threadId();
    const same = new Set(m.asks().filter((a) => str(a.thread) === th).map((a) => str(a.id)));
    const next = nextOpen(lastOrder, props.id, order().filter((id) => !same.has(id)));
    if (next) {
      advanced([`ask:${next}`]);
      handOff(rootEl, "snoozed");
      openAsk(next, { replace: true });
    } else leaveLast("snoozed", same);
  };

  // The ask left the queue with no move of this view (answered on another device or from its thread, withdrawn by its
  // asker, its thread snoozed or settled elsewhere): the queue moves on, never stranding the member on it. Only for an
  // ask that was waiting when it opened here.
  createEffect(
    // A part of its own still answerable on it (a secret its answer unlocked) keeps it, as `after` does.
    () => (ask() ? ([rqOn(), open(), order().includes(props.id), str(ask()?.state), busy() || got.settling() || openParts().some((p) => isOwnPart(p) && partLive(p))] as const) : null),
    (now) => {
      if (!now) return;
      const [on, isOpen, listed, st, mine] = now;
      // An answer of this view's on its way: `after` moves the queue on, and counts it, once it lands.
      if (!on || mine || rqAdvanced || !lastOrder.includes(props.id)) return;
      if (isOpen && listed) return;
      const kind: QueueAction | null = st === "answered" ? "answered" : isDismissal((untrack(ask)?.withdrawn ?? null) as Row | null) ? "dismissed" : null;
      queueMicrotask(() => {
        if (untrack(rqOn) && onThisAsk()) rqMoveOn(kind, undefined, byHand([props.id, untrack(threadId)]) ? kind : null);
      });
    },
  );

  /** Dismissed here: from the list's order the next ask, or the list after the last; opened another way, where Back goes. */
  const dismissed = () => {
    if (!queued()) return void goBack(needs());
    if (isReviewQueueActive()) return void rqMoveOn("dismissed");
    if (singleExpanded()) return void leaveLast("dismissed");
    const next = nextOpen(lastOrder, props.id, order());
    if (next) {
      advanced([`ask:${next}`]);
      handOff(rootEl, "dismissed");
      openAsk(next, { replace: true });
    } else leaveLast("dismissed");
  };

  /** Brings the first question missing an answer into view, its field or options focused, and says what is missing. */
  const showMissing = (missing: Array<[string, Missing]>) => {
    dropPlace();
    setFaults(Object.fromEntries(missing));
    const [pid, what] = missing[0]!;
    requestAnimationFrame(() => {
      const sec = rootEl?.querySelector<HTMLElement>(`[data-part="${CSS.escape(pid)}"]`);
      const field =
        what === "words"
          ? (sec?.querySelector<HTMLElement>("textarea") ?? rootEl?.querySelector<HTMLElement>(".akb textarea"))
          : what === "file"
            ? sec?.querySelector<HTMLElement>(".akfu-drop")
            : sec?.querySelector<HTMLElement>("input");
      const head = sec?.querySelector<HTMLElement>(".akq-h");
      for (const el of [sec, head, field?.closest<HTMLElement>(".akf, .akfu"), sec?.querySelector<HTMLElement>(".akq-er")]) el?.scrollIntoView({ block: "nearest" });
      (field ?? head)?.focus({ preventScroll: true });
    });
  };

  /**
   * What a pinned file's notes, replies and edits add to an answer (`AskPin`'s carry): run once the answer is ready
   * (after any of the ask's page notes still on their way have landed). It first lets every pinned file finish its save,
   * for a bounded while, and only then reads each file's save state: the held edits go with the answer only while every
   * pinned file is saved.
   */
  let carry: AnswerCarry | null = null;
  const carried = (verdict: "yes" | "no" | null): Promise<CarryEnd> => (carry ? carry.run(verdict) : Promise.resolve(true));
  /**
   * What goes ahead of an answer the screen does not wait for: nothing (null) with no pinned file; with some, what checks
   * them, when nothing of the member's is on them (`AnswerCarry.clean`). `false`: the answer waits for its carry.
   */
  const aheadOf = (verdict: "yes" | "no" | null) => (carry ? (carry.clean(verdict) ?? false) : null);
  /** The carry stopped the answer: refused (its toast says why), felt as one refused (`warning`); What changes? opened, not. */
  const stoppedCarry = (end: Exclude<CarryEnd, true>) => {
    if (end !== "prompted") hapticNotify("warning");
    dropPlace();
    setBusy(false);
  };
  /**
   * One part's answer, sent now, or behind what goes ahead of it (`answerBehind`): what the toast can take back, and how it
   * ends. Null when it was refused here before anything went: why is said on the part.
   */
  const sendOne = (token: AtOnce, pid: string, value: Record<string, unknown>, ahead: Ahead | null): { taken: Array<{ ask: string; part: string }>; settle: Promise<Settled> } | null => {
    const id = props.id;
    const taken = [{ ask: id, part: pid }];
    const ends = (settle: Promise<string | null>): Promise<Settled> => settle.then((why) => ({ ok: !why, taken: why ? [] : taken, why: why ?? "" }));
    if (ahead) return { taken, settle: trackAnswer(taken, answerBehind(id, token, taken, ahead, () => ends(answerStart(id, pid, value, undefined, { behind: true }).settle))) };
    const started = answerStart(id, pid, value);
    return started.sent ? { taken, settle: trackAnswer(taken, ends(started.settle)) } : null;
  };
  /** `verdict` "rest": a yes to every question not answered yet, sent with the others (a bundle's Approve all). */
  const submit = async (e: MouseEvent, verdict?: "yes" | "no" | "always" | "rest") => {
    const letGo = keepOwn();
    try {
      await submitNow(e, verdict);
    } catch (err) {
      dropPlace();
      throw err;
    } finally {
      letGo();
    }
  };
  const submitNow = async (e: MouseEvent, pressed?: "yes" | "no" | "always" | "rest") => {
    if (busy() || !answerable() || dictating()) return;
    // The Quick review this answer is sent in, read before any wait: one that lands after a step still counts there.
    const rqSessionId = rqOn() ? (reviewQueue()?.id ?? null) : null;
    // Updated by its asker and not looked at yet: the press shows what changed, and sends nothing it did not read.
    if (waiting()) return showChanges();
    // An ask that opened by itself after an answer takes a press only once it had been in place a while: a moment where
    // Undo takes the answer back, longer where nothing does (it goes outside, deletes, or is acted on as it is given:
    // `recall.ts`).
    const said = pressed && { kind: pressed === "rest" ? "yes" : pressed };
    const final = pressed !== "no" && (outsideOrDeleting(ask() ?? {}) || qs().some((q) => !q.skipped && !canRecallAnswer(q.part, said ?? q.value)));
    if (!(final ? pressSettled : pressCounts)(`ask:${props.id}`, clickStart(e))) return;
    letPlaceGo?.();
    titleWaits = false;
    if (pressed === "rest") {
      if (uploading()) return;
      stageAll(
        props.id,
        qs().flatMap((q) => (pickedAny(q) ? [] : [q.part])),
        "yes",
      );
      flush();
    }
    const verdict = pressed === "rest" ? undefined : pressed;
    const list = qs();
    if (!list.length) return;
    notesSent = new Map(list.map((q) => [str(q.part.id), notesFor(q.part)]));
    // A file still on its way: nothing is sent until it is up (the bar says so, its buttons held).
    if (uploading()) return;
    dropPlace();
    sentFrom = placeOf(rootEl, pressed && pressed !== "rest" ? pressed : "send");
    sentOnPin = pinned() && !!pinVerdict() && !reopensRequest(verdict, str(list[0]!.part.id));
    setRefused("");
    // A note added on the ask's pages still on its way (drawn, and counted in Send notes, at once): the answer waits for
    // it, so it never goes for a note the hub refused. Taken, as it nearly always is, it was a moment's wait.
    const pages = askPageIds(ask());
    if (notesGoing(pages)) {
      setBusy(true);
      const why = await notesLanded(pages);
      setBusy(false);
      if (why) {
        // Refused before any answer went: felt as one refused (`warning`), as the bar says why.
        hapticNotify("warning");
        return void setRefused(why);
      }
    }
    // One question, answered by its verdict.
    if (list.length === 1 && verdict) {
      const p = list[0]!.part;
      const pid = str(p.id);
      const value = verdict === "always" ? { kind: "always", limits: {} } : { kind: verdict };
      const push = armSetup(ask(), [{ part: pid, value }]);
      const draftYes = verdict === "yes" && str(spec(p).kind) === "draft";
      // Nothing to carry and nothing that must go first: the answer goes now and the screen moves on at once.
      const ahead = goesAtOnce(props.id, [{ part: p, value, draftYes }]) ? aheadOf(verdict === "no" ? "no" : "yes") : false;
      if (ahead !== false) {
        const id = props.id;
        const token = beginAtOnce(id);
        if (!token) return dropPlace();
        const now = sendOne(token, pid, value, ahead);
        if (!now) return void endAtOnce(id, token);
        const said = after(now.taken, verdict !== "no", { [pid]: { kind: verdict === "always" ? "yes" : verdict } }, false, rqSessionId, push);
        settleLater(id, token, now.taken, now.settle, said, push, rqSessionId);
        return;
      }
      setBusy(true);
      // What was written on a pinned file goes with the answer, now that it is ready to go (DELIVERABLES_UNIFIED_SPEC 11.4).
      const end = await carried(verdict === "no" ? "no" : "yes");
      if (end !== true) return void stoppedCarry(end);
      let ok: boolean;
      if (verdict === "yes" && str(spec(p).kind) === "draft") ok = await sendDraft(props.id, p);
      else ok = !(await answered(props.id, pid, verdict === "always" ? { kind: "always", limits: {} } : { kind: verdict }));
      setBusy(false);
      if (ok) {
        dropPlace();
        after([{ ask: props.id, part: pid }], verdict !== "no", { [pid]: { kind: verdict === "always" ? "yes" : verdict } }, false, rqSessionId, push);
        void landIn(push, rqSessionId);
      }
      return;
    }
    const missing = list.flatMap((q) => {
      const what = missingOf(q);
      return what ? [[str(q.part.id), what] as [string, Missing]] : [];
    });
    // The one nearest the top first, as they are read.
    if (missing.length) return showMissing(asRead(missing, ([pid]) => pid));
    setFaults({});
    const sending = list.filter((q) => q.value && !q.skipped);
    if (!sending.length) return dropPlace();
    const push = armSetup(
      ask(),
      sending.map((q) => ({ part: str(q.part.id), value: q.value as { kind?: unknown } })),
    );
    const isDraftYes = (q: QState) => str(spec(q.part).kind) === "draft" && q.value?.kind === "yes";
    // Nothing to carry, no draft's yes, nothing that must go first: every answer goes now, in one step (one question:
    // as its own button sends it), and the screen moves on at once.
    // Several go in one batch only for an ask the record answers in one (`batchGoesAtOnce`): one that goes outside or
    // deletes is answered part by part after the batch's answer, so it waits for the hub before its toast and Undo.
    const several = list.length > 1;
    const only = sending.length === 1 ? sending[0]!.value?.kind : null;
    const ahead = (!several || batchGoesAtOnce(props.id)) && goesAtOnce(props.id, sending.map((q) => ({ part: q.part, value: q.value as Record<string, unknown>, draftYes: isDraftYes(q) }))) ? aheadOf(only === "yes" || only === "no" ? only : null) : false;
    if (ahead !== false) {
      const id = props.id;
      const token = beginAtOnce(id);
      if (!token) return dropPlace();
      const values = Object.fromEntries(sending.map((q) => [str(q.part.id), q.value as Row]));
      if (!several) {
        const q = sending[0]!;
        const pid = str(q.part.id);
        const now = sendOne(token, pid, q.value as Record<string, unknown>, ahead);
        if (!now) return void endAtOnce(id, token);
        const said = after(now.taken, q.value!.kind === "yes", values, false, rqSessionId, push);
        settleLater(id, token, now.taken, now.settle, said, push, rqSessionId);
        return;
      }
      const answers = sending.map((q) => ({ part: str(q.part.id), value: q.value as Record<string, unknown> }));
      const behind = answers.map((a) => ({ ask: id, part: a.part }));
      const now = ahead ? { taken: behind, settle: trackAnswer(behind, answerBehind(id, token, behind, ahead, () => answerManyNow(id, answers, { quiet: true, by: token }).settle)) } : answerManyNow(id, answers, { by: token });
      const said = after(now.taken, sending.every((q) => q.value?.kind === "yes"), values, false, rqSessionId, push);
      settleLater(id, token, now.taken, now.settle, said, push, rqSessionId);
      return;
    }
    setBusy(true);
    const end = await carried(sending.length === 1 && (sending[0]!.value?.kind === "yes" || sending[0]!.value?.kind === "no") ? (sending[0]!.value!.kind as "yes" | "no") : null);
    if (end !== true) return void stoppedCarry(end);
    // One question: its answer, as its own button sends it.
    if (list.length === 1) {
      const q = sending[0]!;
      const why = await answered(props.id, str(q.part.id), q.value as Record<string, unknown>);
      setBusy(false);
      if (!why) {
        dropPlace();
        after([{ ask: props.id, part: str(q.part.id) }], q.value!.kind === "yes", { [str(q.part.id)]: q.value as Row }, false, rqSessionId, push);
        void landIn(push, rqSessionId);
      }
      return;
    }
    // Several: every answer but a draft's yes in one step, all taken or none; only then does a draft go out, as it
    // reads now, so a refused step never leaves one sent. An ask the record answers only part by part (one that goes
    // outside or deletes, never in a batch) is answered so, each part as its own button would.
    const taken: Array<{ ask: string; part: string }> = [];
    const rest = sending.filter((x) => !isDraftYes(x));
    const answers = rest.map((q) => {
      const pid = str(q.part.id);
      const { value, note, ...carried } = joinNotes(props.id, pid, q.value as Record<string, unknown>);
      return { ask: props.id, part: pid, value, ...(note ? { note } : {}), ...carried, ...expectRev(props.id, pid) };
    });
    // As the ask stands before the copy draws these on it.
    const oneByOne = inKeptOrder(untrack(parts), rest.map((q) => ({ part: str(q.part.id), value: q.value as Record<string, unknown> })));
    let why = "";
    let stopped: string | null = null;
    let left = false;
    stopSeen(props.id);
    // Felt once under the finger for the whole step: `success` as the first answer goes out (in the call that sends it,
    // never after the hub's round trip), a `warning` if any is refused. Each part inside answers quietly.
    let feltYes = false;
    const yes = (): void => {
      if (feltYes) return;
      feltYes = true;
      hapticNotify("success");
    };
    // Proposals the member edited in place go as they left them: every edit first (`askEditSend.ts`), then the answers
    // in one step. Refused, nothing is answered and the edits stay.
    const edited = await flushEdits(props.id, answers.filter((a) => confirms(a.value)).map((a) => a.part)).catch((err: unknown) => {
      hapticNotify("warning");
      throw err;
    });
    if (edited) {
      hapticNotify("warning");
      setBusy(false);
      setRefused(edited);
      return;
    }
    if (answers.length) {
      try {
        const going = withOnce(answering([props.id], send("ask.answer_many", { answers, through: "web" }))).answer;
        yes();
        const res = await going;
        if (!res.ok) {
          why = refusalWords(res.reason);
          stopped = stoppedPart(res.rejected);
          if (isRewrittenRefusal(res.reason)) for (const a of answers) refusedAsRewritten(props.id, a.part, why);
        } else {
          const out = (res.output ?? {}) as Row;
          left = Array.isArray(out.left_asks) && (out.left_asks as unknown[]).map(str).includes(props.id);
        }
      } catch (err) {
        why = refusalWords(err instanceof Error ? err.message : "connection");
      }
    }
    if (why) {
      hapticNotify("warning");
      setBusy(false);
      // One change stopped the rest: why is said on it, and the page goes to it.
      if (stopped && answers.some((a) => a.part === stopped)) stopAt(props.id, stopped);
      else setRefused(why);
      return;
    }
    if (left) {
      // In an order that clears none of them (`inKeptOrder`).
      for (const a of oneByOne) {
        const refusedWhy = await answered(props.id, a.part, a.value, undefined, QUIET);
        if (refusedWhy) {
          hapticNotify("warning");
          setBusy(false);
          setRefused(refusedWhy);
          return;
        }
        taken.push({ ask: props.id, part: a.part });
      }
    } else {
      for (const a of answers) {
        release(props.id, a.part);
        clearAskNotes(props.id, a.part);
        taken.push({ ask: props.id, part: a.part });
      }
    }
    for (const q of sending.filter(isDraftYes)) {
      if (!(await sendDraft(props.id, q.part, { ...QUIET, sent: yes }))) {
        hapticNotify("warning");
        setBusy(false);
        return;
      }
      taken.push({ ask: props.id, part: str(q.part.id) });
    }
    setBusy(false);
    dropPlace();
    after(
      taken,
      rest.every((q) => q.value?.kind === "yes"),
      Object.fromEntries(sending.map((q) => [str(q.part.id), q.value as Row])),
      false,
      rqSessionId,
      push,
    );
    void landIn(push, rqSessionId);
  };

  // ---- A part answered by its own controls, and the parts it waits on ----
  /** Waits until `ok` holds, looked at every moment; false when `ms` ran out or this view went first. */
  const until = async (ok: () => boolean, ms: number): Promise<boolean> => {
    const end = performance.now() + ms;
    for (let wait = 20; !gone; wait = Math.min(250, wait * 1.25)) {
      if (untrack(ok)) return true;
      if (performance.now() > end) return false;
      await new Promise((r) => setTimeout(r, wait));
    }
    return false;
  };
  /** No answer given here is still on its way, nor the record of one still being read. */
  const idle = () => !busy() && !got.settling() && !atOnceNow(props.id);

  /**
   * An answer is about to go: the parts with controls of their own stay as they are, with what is typed in them, until
   * it has landed and been read (`going`). The way to let go of them, called once it was sent or refused; nothing when
   * no such part is open.
   */
  const keepOwn = (): (() => void) => {
    const own = new Set(openParts().filter((p) => isOwnPart(p) && partLive(p)).map((p) => str(p.id)));
    if (!own.size) return () => {};
    const mine: Going = { by: {}, asked: new Set(asked()), own };
    setGoing(() => mine);
    return () => {
      void (async () => {
        await until(idle, Infinity);
        // The copy can say the answer landed a moment after the hub did: let go once what it asks now is known.
        await until(() => idle() && parts().every((p) => !own.has(str(p.id)) || !!p.answer || askedNow().has(str(p.id))), 2_000);
        setGoing((g) => (g?.by === mine.by ? null : g));
      })();
    };
  };
  /** A part its own controls just answered: it alone is let go of, never another with something typed in it. */
  const dropOwn = (pid: string) => {
    setKeptOwn((was) => new Set([...was, pid]));
    void until(() => idle() && !!parts().find((p) => str(p.id) === pid)?.answer, 15_000).then(() => setKeptOwn((was) => new Set([...was].filter((x) => x !== pid))));
  };

  /**
   * A part answered by its own controls, its answer just sent (`OwnSent`): an answer the copy draws ahead of the hub
   * (`ownGoesAtOnce`: a no, a pre-flight approval) moves the screen on at once, as the bar's does, and is taken back the
   * same way if refused; one that is only done once the hub says so (a message sent out, a secret, a lease, a payment, a
   * vault unlocked) moves it on as it is.
   */
  const ownSent = (p: Row, value: Value, going: Promise<string | null>, done = false) => {
    const id = props.id;
    const pid = str(p.id);
    const rqSessionId = rqOn() ? (reviewQueue()?.id ?? null) : null;
    const taken = [{ ask: id, part: pid }];
    const values = { [pid]: value as Row };
    const yes = value.kind === "yes" || value.kind === "given";
    const token = ownGoesAtOnce(p, value) ? beginAtOnce(id) : null;
    if (!token) return void going.then((why) => void (why || after(taken, yes, values, true, rqSessionId, null, done)));
    const settle = trackAnswer(taken, going.then((why) => ({ ok: !why, taken: why ? [] : taken, why: why ?? "" })));
    settleLater(id, token, taken, settle, after(taken, yes, values, true, rqSessionId, null, done), null, rqSessionId, true);
  };
  // What is answered away from the controls here (a sign-in that passed, computer use ready, a payment approved in Link)
  // is answered by the hub itself: the ask that waited on it alone closes under the member, and the screen goes on as from
  // any answer. In a Quick review the queue moves on by its own rule (below the sends).
  let waitedOn: ReadonlySet<string> | null = null;
  createEffect(
    () => (!parked() && ask() ? ([state(), got.settling() || busy() || atOnceNow(props.id), parts()] as const) : null),
    (now) => {
      if (!now) return;
      const [st, mine, list] = now;
      if (st === "open") return void (waitedOn = new Set(list.filter((p) => !p.answer && isElsewherePart(p)).map((p) => str(p.id))));
      if (mine || st !== "answered" || !waitedOn?.size) return;
      const done = list.filter((p) => waitedOn!.has(str(p.id)) && p.answer);
      waitedOn = null;
      if (!done.length || untrack(rqOn) || !untrack(queued) || !onThisAsk()) return;
      const values = Object.fromEntries(done.map((p) => [str(p.id), ((p.answer as Row).value ?? null) as Row | null]));
      const about = untrack(() => aboutNow(done.map((p) => ({ ask: props.id, part: str(p.id) })), true, values));
      showToast({ text: toastText([about]), taken: [], asks: [props.id], reopen: null, ticks: false }, [about]);
      untrack(() => goOn(about, new Set(done.map((p) => str(p.id))), values, null, null));
    },
  );

  /** A part as it is named to the member: the number it has on the page. */
  const answerFirst = (pid: string) => {
    const n = numbers().get(pid);
    return n ? t("asks.view.first", { n }) : ANSWER_EARLIER();
  };
  const qOf = (p: Row): QState => stateOf(props.id, p, notesFor(p));
  const sendable = (q: QState) => canSend(ask() ?? {}, q);
  /** The page as `planOwn.ts` reads it. */
  const pageNow = (): PlanPage<Row, QState> => ({ asked: asked(), staged, qOf, sendable, touched: (q) => touched(props.id, q), own: isOwnPart });
  /** Brings the question that holds a part back into view, and says what it needs. */
  const sayStuck = (q: QState | null): string => {
    if (!q) return ANSWER_EARLIER();
    const id = str(q.part.id);
    const kind = str(spec(q.part).kind);
    if (goingUp(q)) {
      jump(id, "pointer");
      return t("asks.waitUploads");
    }
    // Nothing missing in it: its answer, sent along, would be refused or cleared (`lostIn`). Its own Send takes it.
    if (byItself(ask() ?? {}, q) || isOwnPart(q.part) || sendable(q)) {
      jump(id, "pointer");
      return answerFirst(id);
    }
    showMissing([[id, missingOf(q) ?? (q.words || kind === "text" ? "words" : kind === "file" ? "file" : "pick")]]);
    return answerFirst(id);
  };
  /**
   * Whether an outward draft's edit can still be saved when it is sent: the hub takes one only on an open ask, and only
   * to a part it asks. Not where answering what the draft waits on closes the ask first.
   */
  const canEdit = (pid: string): boolean => {
    if (state() !== "open") return false;
    if (hubAsked().has(pid)) return true;
    return !closesWith(parts(), new Map(waitsOn(parts(), pid, pageNow()).map((q) => [str(q.part.id), q.value ?? { kind: "text", text: "" }] as const)));
  };

  /**
   * Before a part with controls of its own sends (`EnsureActive`): the hub takes an answer only to a part it asks, and
   * this page shows a follow-up as soon as the option it hangs on is picked. So what it waits on is answered first, as it
   * stands here with its comment and files, and the screen stays. So is whatever else the member put on the page, where
   * the part, answered with `value`, closes the ask, asked by the hub already or not. Null once the part can go; else why not.
   */
  const ensureActive = async (pid: string, value: Value): Promise<string | null> => {
    const id = props.id;
    // An earlier answer still on its way (the bar's, a moment ago) is what it may be waiting on.
    if (!untrack(idle) && !(await until(idle, 15_000))) return t("asks.view.earlier");
    const refuse = (why: string) => {
      hapticNotify("warning");
      return why;
    };
    // Asked already, it goes at once: unless it closes the ask, and with it the questions still open beside it.
    const atOnce = () => hubAsked().has(pid) && (!open() || openParts().every(isOwnPart));
    if (atOnce()) return null;
    const closes = (list: Row[]) => activePartIds(list).has(pid) && closesWith(list, new Map([[pid, value]]));
    let rows = parts();
    // Said to stay open, with something typed that would be left behind: this copy can be a moment behind an answer
    // given elsewhere, and the ask close with the words still here. So the hub's record says it. Not read, the copy
    // does, as it is by then: it can have heard that answer meanwhile.
    if (!closes(rows) && leavesBehind(rows, pid, pageNow(), value)) {
      let heard: Row[] | null;
      setBusy(true);
      try {
        heard = await partsHeard(id, parts);
      } finally {
        setBusy(false);
      }
      if (props.id !== id) return t("asks.view.earlier");
      // Its asker's update came in meanwhile: shown, and nothing sent, as for a press made after it (`ownSend`).
      if (waiting()) {
        // Read before the changes are shown: from then on the page has the ask as its asker does.
        const why = rewroteUnseen(pid) ? REWRITTEN() : t("asks.view.updatedNotSent", { who: updater() });
        showChanges();
        return refuse(why);
      }
      rows = heard ?? parts();
      // Closed meanwhile, or the part taken out of it: nothing goes before it, and the hub says what becomes of it.
      if (atOnce() || !rows.some((p) => str(p.id) === pid)) return null;
    }
    if (activePartIds(rows).has(pid) && !closes(rows)) return null;
    if (dictating()) return refuse(t("asks.finishDictating"));
    const plan = planBefore(rows, pid, pageNow(), value);
    if ("stuck" in plan) return refuse(sayStuck(plan.stuck));
    const first = plan.go;
    if (!first.length) return null;
    const letGo = keepOwn();
    setBusy(true);
    setRefused("");
    setFaults({});
    try {
      // As the bar's Send: a note added on the ask's pages lands first, then what the pinned files carry.
      const pages = askPageIds(ask());
      if (notesGoing(pages)) {
        const why = await notesLanded(pages);
        if (why) return refuse(why);
      }
      const verdict = first.length === 1 ? first[0]!.value?.kind : null;
      const end = await carried(verdict === "yes" || verdict === "no" ? verdict : null);
      // What changes? opened: that question is still to answer, so nothing goes, and nothing was refused.
      if (end === "prompted") return ANSWER_EARLIER();
      if (!end) return refuse(t("asks.view.notesNot"));
      const why = await answerEach(id, first);
      if (why) return refuse(why);
      // Taken. The part goes once the ask is read as it is now, so its own answer is what is read last; the hub decides
      // it all the same when that read is slow or fails, or the asker changed the ask meanwhile.
      await until(() => waiting() || !!got.error() || (!got.settling() && hubAsked().has(pid)), 8_000);
      return null;
    } finally {
      setBusy(false);
      letGo();
    }
  };

  // Withdrawn reads "Dismissed" when a member dismissed it, "Withdrawn" when its asker or the record did.
  const badge = () => (
    <Show when={stateWord(ask())}>
      {(label) => (
        <span class="akv-st" data-state={state()}>
          {label()}
        </span>
      )}
    </Show>
  );

  // The keys, on every open ask but a phone's: each said only where it does something here, one line, at the row's end.
  const keys = () => (
    <Show when={!phone()}>
      <ReviewQueueKeys root={() => rootEl} answerable={answerable()} snoozable={snoozes()} single={!rqOn() && (singleExpanded() || alone())} beside={besideAgain()} closes={!rqOn() && !singleExpanded()} />
    </Show>
  );

  const stepper = () => (
    <Show when={queued() && pos() >= 0 && !rqOn()}>
      <QueueSteps at={pos() + 1} of={order().length} onStep={step} />
    </Show>
  );

  /**
   * A Quick review's row: its bar alone, with no trail before it. Close and the trail's Inbox would end the session in the
   * same place, and the project is named under the title. A pop-out has no bar, so it keeps its trail, and nothing in it is
   * laid out as a Quick review (`data-review-queue`).
   */
  const rqRow = () => rqOn() && !isPopoutWindow();
  // The Review queue's bar, in the trail's and the stepper's place: Close, Previous and Next, where the session stands, Snooze.
  const rqAt = () => reviewQueuePosition(props.id, order());
  const queueBar = () => (
    <Show when={rqOn()}>
      <ReviewQueueBar
        current={rqAt().current}
        total={rqAt().total}
        canPrev={rqPos() > 0}
        canNext={rqPos() >= 0 ? rqPos() < rqOrder().length - 1 : state() === "answered" || !!nextReviewAsk(lastOrder, props.id, rqOrder())}
        onStep={step}
        onExit={exitQueue}
        thread={open() ? threadId() : null}
        threadName={str(src.thread()?.title)}
        snoozeMenu={snoozeMenu}
        onSnoozeOpen={(o) => setRqSnooze(o)}
        onSnoozed={rqSnoozed}
        phone={phone()}
      />
    </Show>
  );
  /** Expanded from beside the list, with room for both: the way back beside it, in the same place. The trail is the way out. */
  const singleBar = () => (
    <Show when={besideAgain()}>
      <SingleAskFocusBar onBeside={showBeside} />
    </Show>
  );
  /**
   * The question the queue's 1 to 9 pick on: the one focused (its heading, or anything in it) when it offers options to
   * choose from, else the first that does. A choice or a pick, or a yes or no among several questions (drawn as options
   * there, as `Questions.tsx` draws them).
   */
  const optEligible = (q: QState) => {
    const k = str(spec(q.part).kind);
    return k === "choice" || k === "pick" || (VERDICTS.has(k) && numbers().has(str(q.part.id)));
  };
  const optTarget = createMemo(() => {
    const list = qsRead().filter(optEligible);
    const focused = rqFocusPart();
    return str((focused ? list.find((q) => str(q.part.id) === focused) : undefined)?.part.id ?? list[0]?.part.id);
  });

  /** The ask pins a deliverable: its answers stand in for the answer bar's when its one question is a yes or a no. */
  const [pinned, setPinned] = createSignal(false, { ownedWrite: true });
  /** The live row's pin facts, each a primitive through a memo: they move only when the pins do (`AskPin`'s read key). */
  const pinnedCount = createMemo(() => pinsExpected(live()?.pinned_deliverables_count));
  const pinsRev = createMemo(() => Number(live()?.pins_rev ?? 0) || undefined);
  const pinVerdict = () => qs().length === 1 && JUDGED.has(str(spec(qs()[0]!.part).kind));
  /** What a pinned file is asked about reads before the file, and its answers right under the file: also once answered. */
  const askedFirst = () => pinned() && shown().length === 1 && JUDGED.has(str(spec(shown()[0]!).kind));
  /** Shows something to judge: its own blocks, or a part that is a page, a draft, a change or an approval. */
  const judge = createMemo(() => (Array.isArray(ask()?.blocks) && (ask()!.blocks as unknown[]).length > 0) || shown().some((p) => JUDGED.has(str(spec(p).kind))));
  /** Answer in words, at the end of an outward draft's own answers: it opens the field under the card, the caret in it. */
  const inWords = (p: () => Row) => (
    <Show when={partLive(p()) && !heldOf(props.id, str(p().id)).open}>
      <button
        type="button"
        class="lk"
        onClick={() => {
          // Its button may stand in the page's foot: the field it opens is the part's, on the page.
          hold(props.id, str(p().id), { open: true });
          flush();
          rootEl?.querySelector<HTMLElement>(".od-words :is(input, textarea)")?.focus();
        }}
      >
        {t("asks.inWords")}
      </button>
    </Show>
  );
  /** Its questions, and where each stands now: what Send would give it, or what was answered (`AnswerGlance`). */
  const glance = createMemo((): Glance[] => {
    if (shown().length < 2 || bundled.bundle()) return [];
    const at = new Map(qs().map((q) => [str(q.part.id), q] as const));
    return shown().map((p): Glance => {
      const of = { part: str(p.id), n: numbers().get(str(p.id)) ?? 1, question: headingOf(p) };
      if (p.answer) return { ...of, answer: decision(p).line, state: "answered" };
      const q = at.get(of.part);
      if (!open()) return { ...of, answer: t("asks.notAnswered"), state: "none" };
      if (!q) return { ...of, answer: t("asks.gl.toFill"), state: "below" };
      return { ...of, ...glanceOf(props.id, q) };
    });
  }, { equals: sameContent });
  /** With the column to itself, its files stand beside the decision (`asks_notices_ux_v2`, ask-stage.css). */
  const sideBySide = createMemo(() => pinned() && !page() && hasFeature("asks_notices_ux_v2"));
  /** The answers are read at the top of the page now: the bar does not say them a second time (`ask-stage.css`). */
  const [glanced, setGlanced] = createSignal(false, { ownedWrite: true });
  // ---- The foot: every ask is answered there. A pinned file's verdict and a part's own answers are drawn into it ----
  const [footEl, setFootEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  /** The one live part answered by its own buttons, whose buttons stand in the foot: a draft to send, an approval. */
  const ownInFoot = () => ((live) => (live.length === 1 && shown().length === 1 && (isOutwardDraftPart(live[0]!) || isPreflightPart(live[0]!) || isComputerUsePart(live[0]!)) ? live[0]! : null))(openParts().filter(partLive));
  const footFor = createMemo(() => (page() || !answerable() ? "" : pinned() && pinVerdict() ? "pin" : ownInFoot() ? "own" : ""));
  const backing = () => <Backing ask={ask()!} id={`akv-${props.id}-bg`} thread={threadId()} onPage={setPage} to={noteTo()} />;

  /**
   * What is done with the ask besides answering it, in its title's row at every width: Open thread (else its task,
   * else its routine; Back returns here), Snooze beside the Inbox's list or expanded, Copy ID (open or closed: named in a
   * message, it becomes a chip), then More (Dismiss ask, on any open ask, never while an answer settles) or, once it is
   * closed, its own window. Their words show where the row has the room (`.akv-al`, ask-view.css). Drawn once and reading the ask as it stands: a sync of it never closes a menu open here.
   */
  const actions = () => (
    <span class="akv-acts" role="group" aria-label={t("asks.view.this")}>
      <OpenSource ask={ask()!} class="btn ask-src" />
      {/* Snooze, never while an answer settles: the menu S opens. A phone's is the row's own swipe. */}
      <Show when={!phone() && !isPopoutWindow() && !rqOn() && !singleExpanded() && snoozeThread()}>
        {(id) => <SnoozeMenu thread={id()} until={snoozedUntil(src.thread(), now())} class="btn akv-sz" label={t("asks.snooze")} name={str(src.thread()?.title) || undefined} menu={snoozeMenu} onOpen={(o) => setRqSnooze(o)} onSnoozed={snoozedBeside} />}
      </Show>
      {/* Expanded, in the same place: its menu is the one S opens. */}
      <Show when={singleExpanded() && snoozeThread()}>
        {(id) => <QueueSnooze class="btn akv-sz" thread={id()} name={str(src.thread()?.title)} menu={snoozeMenu} onOpen={(o) => setRqSnooze(o)} onSnoozed={singleSnoozed} phone={phone()} />}
      </Show>
      <CopyIdButton id={props.id} kind="ask" class="ib" />
      <Show when={open() && !got.settling()}>
        <AskMoreMenu ask={ask()!} thread={src.thread()} role={src.role()} onDone={dismissed} focuses={queued} sheet />
      </Show>
      <Show when={!open() && offersPopout(`ask:${props.id}`)}>
        <button type="button" class="ib akv-pop" aria-label={t("asks.openWindow")} title={t("asks.openWindow")} onClick={() => void openInNewWindow(askPopoutTarget(props.id, project(), str(ask()?.title)))}>
          <Ic i="i-open-app" class="ic s" />
        </button>
      </Show>
    </span>
  );
  /** The title is one line, cut with an ellipsis; pressed, it shows whole, and once more it is one line again. */
  const [whole, setWhole] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => props.id,
    () => void setWhole(false),
  );
  const headed = () => (ask() && titleOf(ask()!)) || t("asks.ask");

  const body = () => (
    <Show
      when={!page()}
      fallback={
        <Show when={page()} keyed>
          {(pg) => <PageView page={pg} id={`akv-${props.id}`} onBack={() => setPage(null)} live={answerable()} watch={() => ask()?.rev} ask={props.id} noteTo={noteTo()} />}
        </Show>
      }
    >
      {/* Withdrawn says so at the top; under it, the member who dismissed it, and why, when the asker or they said. */}
      <Dismissed ask={ask()!} id={`akv-${props.id}-wd`} class="akv-wd">
        {(note) => <Words text={note} id={`akv-${props.id}-wn`} class="akm" />}
      </Dismissed>
      <Ledger ask={ask()!} id={`akv-${props.id}-l`} questions={shown().length > 1 && !bundled.bundle() ? shown().map((p) => ({ part: str(p.id), n: numbers().get(str(p.id))!, heading: headingOf(p) })) : []} onJump={jump} told={shareTold() || (shareAnswered() && answeredTold())} changesOpen={changesOpen()} noteTo={noteTo()} glance={glance()} decided={state() === "answered"} onGlance={setGlanced}
        // A phone's answer bar ends the ask, screens below: the same send, where the answers are read.
        send={
          <Show when={phone() && answerable() && shown().length > 1 && shown().every((p) => saysItAll(p)) && qs().every((q) => !missingOf(q)) && qs().some((q) => !!q.value)}>
            <button type="button" class="btn pri agl-send" data-hold="" disabled={busy() || uploading() || dictating()} onClick={(e) => void submit(e)}>
              {sendWords(props.id, qs())}
            </button>
          </Show>
        }
      />
      {/* A revision the ask pins (DELIVERABLES_UNIFIED_SPEC 11.4): the file itself, between the facts and the question. */}
      <AskPin ask={props.id}
        askRev={ask()?.rev as number | string | undefined}
        answerable={answerable()}
        verdict={pinVerdict()}
        busy={busy()}
        extraNotes={pinVerdict() ? notesFor(qs()[0]!.part, false) : 0}
        onAnswer={(e, v) => void submit(e, v)}
        part={pinVerdict() ? str(qs()[0]!.part.id) : undefined}
        thread={threadId()}
        project={project()}
        why={refused() || (pinVerdict() ? str(heldOf(props.id, str(qs()[0]!.part.id)).why) : "")}
        composer={RequestComposer}
        foot={footFor() === "pin" ? footEl() : null}
        onPinned={setPinned}
        onCarry={(c) => (carry = c)}
        onNotesCount={setPinNotes}
        // How many files it pins and when that last moved, from the row as synced now (never one an update holds back):
        // a pin that lands while the ask is open draws at once. Through memos, so another write of the row reads nothing.
        pinnedCount={pinnedCount()}
        pinsRev={pinsRev()}
      />
      <Show when={Array.isArray(ask()?.blocks) && (ask()!.blocks as unknown[]).length > 0}>
        <div class="akv-mat">
          <ReviewBlocks blocks={ask()?.blocks} ask={props.id} part={answerable() && openParts()[0] ? str(openParts()[0]!.id) : null} thread={threadId()} id={`akv-${props.id}-bk`} live={answerable()} watch={() => ask()?.rev} />
        </div>
      </Show>
      {/* An ask that asks reads its story, what it rests on, then its questions; one that shows something to judge (a
          page, a draft, a change, an approval) reads its story, the thing itself, then what it rests on. */}
      <Show when={!judge()}>{backing()}</Show>
      <Show when={bundled.bundle()}>
        {(b) => (
          <BundleStrip
            bundle={b()}
            ask={{ state: state(), together: !!ask()?.together }}
            index={b().laidOut.map((p) => ((l) => ({ part: str(p.id), n: numbers().get(str(p.id)) ?? 1, ...(l?.scope ? { heading: l.scope, about: [l.name, l.model].filter(Boolean).join(" ") } : { heading: l?.name ?? headingOf(p), about: l?.model ?? "" }) }))(bundled.labelOf(p)))}
            onJump={jump}
          >
            {/* A phone's answer bar stands after the last change: the same actions, where the ask opens. */}
            <Show when={phone() && answerable() && qs().length > 3}>
              <BundleActs bulk={bulk} held={busy() || uploading() || dictating()} onApproveAll={(e) => void submit(e, "rest")} onSend={(e) => void submit(e)} class="abn-acts" />
            </Show>
          </BundleStrip>
        )}
      </Show>
      <div class="akv-parts" data-bundle={bundled.bundle() ? "" : undefined}>
        <For each={laidOut()} keyed={(p) => str(p.id)}>
          {(p) => (
            <>
            <Show when={groupHead(p())}>{(g) => <ScopeHead group={g()} id={groupId(g().key)} />}</Show>
            <Show
              when={!(script() && str(p().id) === scriptPid())}
              fallback={
                <section class="akv-pt akq akv-scp" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    {/* Solid 2's keyed <Show> re-keys only through a callback that takes the key (a zero-argument one does not type). */}
                    <Show when={cardKey()} keyed>
                      {(_key) => <ScriptCard routine={script()!.routine as Row} programs={script()!.programs} places={places()} id={`akv-${props.id}-sc`} />}
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!isSecretPart(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <SecretPart ask={ask()!} part={p()} heading={false} live={partLive(p())} words={wordsTaken(ask(), p())} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} stick={soleSecretBar()} onKept={(name) => after([{ ask: props.id, part: str(p().id) }], true, { [str(p().id)]: { kind: "secret", saved: name } }, true, rqOn() ? (reviewQueue()?.id ?? null) : null)} />
                  </div>
                </section>
              }
            >
            <Show
              when={!isLinkSpendPart(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{spendHeading(p(), ask()?.state)}</span>
                  </h2>
                  <div class="akq-b">
                    <SpendApprovalPart ask={ask()!} part={p()} heading={false} live={partLive(p())} checks={member()} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                  </div>
                </section>
              }
            >
            <Show
              when={!isComputerUsePart(p())}
              fallback={
                <section class="akv-pt akq akq-card" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{CUA_PART_HEADING()}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <ComputerUsePart ask={ask()!} part={p()} heading={false} live={partLive(p())} foot={footFor() === "own" ? footEl() : null} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                  </div>
                </section>
              }
            >
            <Show
              when={!drawsAsConnect(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    {/* A profile's part names its own action as its heading (Allow again, Pair again); the asker's own question wins. */}
                    <span class="akv-q">
                      <Show when={headingOf(p()) === CONNECT_PART_HEADING()} fallback={headingOf(p())}>
                        <ConnectHeading part={p()} />
                      </Show>
                    </span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <ConnectPart ask={ask()!} part={p()} heading={false} live={partLive(p())} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                    {/* Answered in words here too, as any sign-in is ("Use the shared mailbox instead"). */}
                    <Show when={partLive(p())}>
                      <div class="ask akv-ctl">
                        <div class="pt">
                          <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                        </div>
                      </div>
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!isOutwardDraftPart(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <OutwardDraftPart ask={ask()!} part={p()} heading={false} canEdit={canEdit(str(p().id))} canSaveEdits={hubAsked().has(str(p().id))} live={partLive(p())} foot={footFor() === "own" ? footEl() : null} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} trail={outwardDraftsOffered() ? inWords(p) : undefined} onSent={(value, going) => ownSent(p(), value, going)} />
                    {/* Answered in words here too: words never send, sign or lease anything. The button is the card's own,
                        at the end of its answers; the field it opens stands under the card. Under the card from before
                        NI-W5, both stand here. */}
                    <Show when={partLive(p())}>
                      <Show
                        when={outwardDraftsOffered()}
                        fallback={
                          <div class="ask akv-ctl">
                            <div class="pt">
                              <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                            </div>
                          </div>
                        }
                      >
                        <div class="ask akv-ctl od-words">
                          <div class="pt">
                            <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words={false} note beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                          </div>
                        </div>
                      </Show>
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!isPreflightPart(p())}
              fallback={
                <section class="akv-pt akq akq-card" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <PreflightApprovalPart ask={ask()!} part={p()} heading={false} live={partLive(p())} foot={footFor() === "own" ? footEl() : null} beforeSend={(e, value, final) => ownSend(p(), e, value, final)} ensureActive={(value) => ensureActive(str(p().id), value)} trail={inWords(p)} onSent={(value, going, done) => ownSent(p(), value, going, done)} />
                    {/* Answered in words here too: words never send, sign or lease anything. Its button ends the answers;
                        the field it opens stands here. */}
                    <Show when={partLive(p())}>
                      <div class="ask akv-ctl od-words">
                        <div class="pt">
                          <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words={false} note beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                        </div>
                      </div>
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!drawsCardApproval(p()) || !answerable() || !!p().answer}
              fallback={
                <section class={{ "akv-pt": true, akq: true, "akq-capr": shareTold() }} data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class={{ "akv-q": true, "u-sr": shareTold() }}>{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <CardApprovalPart ask={ask()!} part={p()} beforeSend={(e, value) => ownSend(p(), e, value)} onTerms={setTermsTold} onSent={(value, going) => ownSent(p(), value, going)} />
                    <div class="ask akv-ctl">
                      <div class="pt">
                        <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words wordsOnly note={false} beforeSend={(e, value) => ownSend(p(), e, value)} onSent={(value, going) => ownSent(p(), value, going)} />
                      </div>
                    </div>
                  </div>
                </section>
              }
            >
            <Show
              when={!isSecretLeasePart(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <SecretLeasePart ask={ask()!} part={p()} heading={false} live={partLive(p())} manage={member()} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                    {/* Answered in words here too: words never send, sign or lease anything. */}
                    <Show when={partLive(p())}>
                      <div class="ask akv-ctl">
                        <div class="pt">
                          <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                        </div>
                      </div>
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!isVaultUnlockPart(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <VaultUnlockPart ask={ask()!} part={p()} live={partLive(p())} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                    {/* Answered in words here too: words never unlock anything. */}
                    <Show when={partLive(p())}>
                      <div class="ask akv-ctl">
                        <div class="pt">
                          <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                        </div>
                      </div>
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!isCardSavePart(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <CardSavePart ask={ask()!} part={p()} live={partLive(p())} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                    {/* Answered in words here too: words never save a card. */}
                    <Show when={partLive(p())}>
                      <div class="ask akv-ctl">
                        <div class="pt">
                          <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                        </div>
                      </div>
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!isLockedSpendPart(p()) || !partLive(p())}
              fallback={
                <section class="akv-pt akq" data-part={str(p().id)} aria-labelledby={`akv-${props.id}-${str(p().id)}-h`}>
                  <h2 class="akq-h" id={`akv-${props.id}-${str(p().id)}-h`} tabindex="-1">
                    <Show when={numbers().get(str(p().id))}>{(n) => <span class="n num">{n()}</span>}</Show>
                    <span class="akv-q">{headingOf(p())}</span>
                  </h2>
                  <div class="akq-b">
                    <RewriteWatch ask={props.id} part={p()} />
                    <VaultSpendPart ask={ask()!} part={p()} live={partLive(p())} beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                    {/* Answered in words here too: words never unlock anything. */}
                    <Show when={partLive(p())}>
                      <div class="ask akv-ctl">
                        <div class="pt">
                          <PartControls ask={props.id} title={str(ask()!.title)} part={p()} first={false} always={false} words beforeSend={(e, value) => ownSend(p(), e, value)} ensureActive={(value) => ensureActive(str(p().id), value)} onSent={(value, going) => ownSent(p(), value, going)} />
                        </div>
                      </div>
                    </Show>
                  </div>
                </section>
              }
            >
            <Show
              when={!shareAnswered()}
              fallback={
                <CardAnsweredPart
                  ask={ask()!}
                  part={p()}
                  id={`akv-${props.id}-${str(p().id)}`}
                  heading={headingOf(p())}
                  decided={<Decided part={p()} key={`akv-${props.id}-${str(p().id)}`} full line={shareSaid(p(), !!str(ask()?.project))} />}
                  words={<ReadPart ask={ask()!} part={p()} id={`akv-${props.id}-${str(p().id)}`} n={numbers().get(str(p().id)) ?? null} thread={threadId()} watch={() => ask()?.rev} />}
                  onTerms={setAnsweredTold}
                />
              }
            >
            <Show
              when={partLive(p())}
              fallback={<ReadPart ask={ask()!} part={p()} id={`akv-${props.id}-${str(p().id)}`} n={numbers().get(str(p().id)) ?? null} thread={threadId()} watch={() => ask()?.rev} placing={placing(p())} under={under(p())} />}
            >
              <Question
                ask={ask()!}
                part={p()}
                n={numbers().get(str(p().id)) ?? null}
                id={`akv-${props.id}-${str(p().id)}`}
                thread={threadId()}
                watch={() => ask()?.rev}
                fault={faults()[str(p().id)] ?? null}
                fresh={fresh(str(p().id))}
                beforeSend={(e, value) => ownSend(p(), e, value)}
                ensureActive={(value) => ensureActive(str(p().id), value)}
                disabled={busy()}
                notes={notesFor(p())}
                barSays={barSaysFor()}
                label={bundled.labelOf(p())?.text}
                placing={placing(p())}
                under={under(p())}
                // Several questions: a comment is one quiet line under each until it is wanted, never an open field on every one.
                quiet={!!bundled.bundle() || numbers().size > 1}
                rqOptTarget={!isPopoutWindow() && optTarget() === str(p().id)}
              />
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </Show>
            </>
          )}
        </For>
      </div>
      <Show when={judge()}>{backing()}</Show>
    </Show>
  );

  /** Words of the ask, or of a page it brings, cited in its thread's next message (`target`). */
  const cite = (excerpt: string, comment: string) => {
    const to = target();
    if (!to) return;
    addCite(to, excerpt, comment);
    toast(t("asks.view.cited"));
  };

  return (
    <div ref={(el: HTMLDivElement) => (rootEl = el)} class={{ main: stands() !== "", nar: true, akv: true }} data-parked={stands()} aria-hidden={parked() ? "true" : undefined} inert={parked() ? true : undefined} data-keys={!isPopoutWindow() ? "" : undefined} data-ask={stands() === "ready" ? "" : props.id} data-state={state() || undefined} data-review-queue={rqRow() ? "" : undefined} data-single-expand={singleExpanded() ? "" : undefined} data-stage={sideBySide() ? "" : undefined} data-glanced={glanced() ? "" : undefined} aria-busy={got.loading() ? "true" : undefined}>
      {/* A pop-out window (Wave N3) is this ask alone under its own bar: no stepper through the Inbox, no queue. Its
          sync's words stay; narrow, its title stays too. Its trail starts at the screen it was opened on. */}
      <Show
        when={phone()}
        fallback={
          <div class="akv-nav" data-trail-host>
            {/* Beside the Inbox's list there is nothing to go up to: it closes. */}
            <Show
              when={!inboxBeside()}
              fallback={
                <>
                  <button type="button" class="ib akv-x" aria-label={t("asks.w.close")} title={t("asks.w.close")} onClick={closeToList}>
                    <Ic i="i-x" />
                  </button>
                  <button type="button" class="ib akv-exp" aria-label={t("asks.expand")} title={t("asks.expand")} onClick={expand}>
                    <Ic i="i-full" class="ic s" />
                  </button>
                </>
              }
            >
              <Show when={!rqRow()}>
                <ScreenTrail shape="stacked" onGo={goUp} />
              </Show>
            </Show>
            {/* Beside the trail, never at the row's end: a toast that is not about an answer stands top right over that end. */}
            <Show when={!isPopoutWindow()}>
              <Show when={!singleExpanded()} fallback={singleBar()}>
                {stepper()}
              </Show>
              {queueBar()}
            </Show>
            <SyncChromeStatus />
            <Show when={!isPopoutWindow()}>
              <span class="akv-end">
                {/* Expanded, or in a Quick review, they stand where they do beside the list: the title never moves. */}
                {keys()}
              </span>
            </Show>
          </div>
        }
      >
        <header class="pgh u-trail-h">
          {/* In a Quick review its bar has the first row in the trail's place, with what is done with the ask at its end as
              ever, before the title in the page as on the screen. */}
          <Show when={rqRow()} fallback={<ScreenTrail shape="stacked" onGo={goUp} />}>
            {queueBar()}
            <SyncChromeStatus />
            <Show when={ask()}>{actions()}</Show>
          </Show>
          <h1 class="tt who one akv-t u-trail-who" id={phone() && ask() ? hid : undefined} tabindex="-1" title={headed()} data-whole={whole() ? "" : undefined} onClick={() => setWhole((w) => !w)}>
            <bdi>{headed()}</bdi>
          </h1>
          {/* Expanded, the row is as ever: the trail is the way out. */}
          <Show when={!rqRow()}>
            <SyncChromeStatus />
            <Show when={ask()}>
              {/* On the trail's row, the title having its own: a phone's first screen keeps the answers and their Send. */}
              <Show when={!singleExpanded()}>{stepper()}</Show>
              {actions()}
            </Show>
          </Show>
        </header>
      </Show>
      <SyncOfflineBar />
      <Switch>
        <Match when={ask()}>
          <Show when={ask()}>
            {(a) => (
              <article class="akv-a" aria-labelledby={hid}>
                <header class="akv-h">
                  <Show when={!phone()}>
                    <div class="akv-tr">
                      <h1 class="tt akv-t" id={hid} tabindex="-1" title={headed()} data-whole={whole() ? "" : undefined} onClick={() => setWhole((w) => !w)}>
                        <bdi>{headed()}</bdi>
                      </h1>
                      {actions()}
                    </div>
                  </Show>
                  <div class="akv-m">
                    {badge()}
                    {/* The record's own asks: a quiet word for what it is about. */}
                    <Show when={categoryOf(a())}>{(c) => <span class="ntc">{c()}</span>}</Show>
                    <AskOrigin ask={a()} thread={src.thread()} role={src.role()} item={src.item()} inThread={underThread()} class="q akv-from" tag={<ProjectTag project={project()} />} />
                  </div>
                  {/* An update its asker made while it was open here: one line, and nothing moves until it is looked at. */}
                  <Show when={waiting()}>
                    <p class="akv-up" role="status">
                      <span>{t("asks.view.updatedBy", { who: updater() })}</span>
                      <button type="button" class="btn" onClick={showChanges}>
                        {t("asks.showChanges")}
                      </button>
                    </p>
                  </Show>
                  {/* An answer on its way to the hub, or why an open ask is only read here: one quiet line. */}
                  <Show when={got.settling() && got.sent() && !got.error()}>
                    <p class="q akv-note" role="status">
                      {isDismissingAsk(props.id) ? t("asks.view.dismissing") : t("asks.view.sending")}
                    </p>
                  </Show>
                  <Show when={why()}>
                    <p class="q akv-note">{why()}</p>
                  </Show>
                </header>
                {/* Settling, and the hub's record of it could not be read yet: what shows is not yet confirmed. */}
                <Show when={got.settling() && got.error()}>
                  <div class="akv-err" role="alert">
                    <p>{got.sent() ? t("asks.view.unconfirmed") : t("asks.view.couldntRefresh")}</p>
                    <button type="button" class="btn" onClick={() => got.retry()}>
                      {t("asks.w.tryAgain")}
                    </button>
                  </div>
                </Show>
                {/* Busy while it settles: the body alone, so the line above it and the box saying why are read out. */}
                <div class="akv-b" ref={(el: HTMLDivElement) => (bodyEl = el)} data-asked-first={askedFirst() ? "" : undefined} aria-busy={got.settling() ? "true" : undefined}>
                  {body()}
                </div>
                {/* A pinned file's verdict, or a part's own answers, drawn here by the file and by the part. */}
                <Show when={footFor()}>
                  <FootSlot kind={footFor()} onEl={setFootEl} />
                </Show>
                <Show when={answerable() && !page() && script() && qs().length === 1}>
                  <div class="akb akv-scb" role="group" aria-label={t("asks.yourAnswer")}>
                    <Refused why={scriptWhy()} />
                    <div class="akb-row" data-fold={scriptFold.folded() ? "" : undefined}>
                      <CommentField ask={props.id} part={scriptPid()} label={t("asks.view.addComment")} class="akb-f" id={`akb-${props.id}-sf`} fold={scriptFold} />
                      <div class="acts akb-acts">
                        <CommentIcon fold={scriptFold} field={`akb-${props.id}-sf`} />
                        <button
                          type="button"
                          class="btn pri"
                          data-hold=""
                          data-answers="yes"
                          disabled={busy() || dictating()}
                          onClick={(e) => void submit(e, "yes")}
                        >
                          {t("asks.approveOn")}
                        </button>
                        <button type="button" class="btn" data-hold="" data-answers="no" disabled={busy() || dictating()} onClick={(e) => void submit(e, "no")}>
                          {t("asks.w.decline")}
                        </button>
                      </div>
                    </div>
                    <p class="q akv-scx">{t("asks.routineHow", { who: whoMid(updater()) })}</p>
                  </div>
                </Show>
                <Show when={answerable() && !page() && qs().length > 0 && !(script() && qs().length === 1) && !(pinned() && pinVerdict())}>
                  <AnswerBar
                    ask={a()}
                    qs={qsRead()}
                    numbers={numbers()}
                    busy={busy()}
                    uploading={uploading()}
                    dictating={dictating()}
                    why={barWhy()}
                    always={qs().length === 1 && canAlways(a(), qs()[0]!.part)}
                    onSend={(e, v) => void submit(e, v)}
                    onJump={jump}
                    bundle={bundled.bundle() ? { scopeOf: (p) => bundled.labelOf(p)?.scope ?? "", bulk, onApproveAll: (e) => void submit(e, "rest") } : undefined}
                  />
                </Show>
              </article>
            )}
          </Show>
        </Match>
        <Match when={got.loading()}>
          <p class="nil akv-ld" role="status">
            {t("asks.w.loading")}
          </p>
        </Match>
        <Match when={got.error()}>
          <div class="akv-nf">
            <p class="nil" role="alert">
              {t("asks.view.couldntLoad")}
            </p>
            <button type="button" class="btn" onClick={() => got.retry()}>
              {t("asks.w.tryAgain")}
            </button>
          </div>
        </Match>
        <Match when={got.missing()}>
          <div class="akv-nf">
            <p class="nil">{t("asks.view.notFound")}</p>
            <button type="button" class="btn" onClick={() => go(needs())}>
              {t("asks.view.backInbox")}
            </button>
          </div>
        </Match>
      </Switch>
      {/* A pinned file's words are noted on in place, by its own Notes. */}
      {/* Drawn over the frame, outside this view: gone with it as it is kept out of sight, never over the ask after it. */}
      <Show when={!parked()}>
        <SelectionMenu onCite={target() ? cite : undefined} within={() => bodyEl} except={RQ_OWN_KEYS} />
        <Confirm
          open={!!leaving()}
          title={t("asks.out.discardAsk")}
          lead=""
          ok={t("asks.out.discard")}
          safe={t("asks.out.keepEditing")}
          danger
          onOk={() => {
            const out = leaving();
            setLeaving(null);
            out?.();
          }}
          onCancel={() => setLeaving(null)}
        />
      </Show>
    </div>
  );
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillAskView?: unknown }).__pillAskView = { spendAmount, chosenOf, answeredAt, readOnlyWhy };
}
