// The ask card (board 16a's shared part, from 9c): its title, who asked,
// then its parts. The one main button is the first thing that is the
// person's to answer; Always makes a standing rule where there is a gate for
// it to cover; any part can be answered in words instead. A choice shows
// every option as a row, the recommended one picked and named, and Choose
// sends what is picked. An answer the hub would not take says why where it
// was given, and words typed stay in their field. A large ask (round 32)
// stays one card, with Read it all opening the whole of it on its own screen.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import { useParked } from "../thread/parked";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { hashOf } from "../route";
import { Words as MdWords } from "../md/Words";
import { send, status, useRow } from "../sync";
import { ago, cap, Ic, str } from "../ui";
import { hapticNotify } from "../platform/haptics";
import { CopyIdButton } from "../CopyId";
import { AskMoreMenu, Dismissed, askerName, dismissAbout, dismissOpenIn, dismissedHere, inTurn, isDismissal, isSettledAskThread, openDismiss, stateWord } from "./DismissAsk";
import { DraftEditor, isSending, sendDraft } from "./Draft";
import { fetchAsk, forgetAsk, onAnswerTaken, partsHeard } from "./askRow";
import { PlayAloud } from "../voice/PlayAloud";
import { askSpoken } from "../voice/speak";
import { Options } from "./Options";
import { choicesOf, gatesOf } from "./quick";
import { isOwnPart, lateOwnPart } from "./ownParts";
import { ANSWER_EARLIER, alwaysLineNode, alwaysLineProject, alwaysScope, canAlways, sendTo } from "./refusal";
import { actionWords, changeFields } from "./fields";
import { dismissChanged, heldNow, heldOf, hold, offersOf, seenRev, wordsGone } from "./held";
import { readDictationSignature } from "../dictation/signature";
import { DictatedBadge } from "../dictation/DictatedBadge";
import { VoiceButton } from "../dictation/VoiceButton";
import { insertAt } from "../dictation/record";
import { VoiceBar, VoiceNotice, dictatingIn, useVoiceHost } from "../dictation/voiceHost";
import { wordsDecision } from "./dictatedAnswer";
import { NOTE_UPLOADING, noteGoing } from "./noteWords";
import { shareSaid } from "./cardApproval";
import { contextOf, joinWords, sourceThread, takesNote, trailAt } from "./lead";
import { AskOrigin, OpenThread } from "./AskOrigin";
import { Lead, NoteField, NoteToggle, SavedNote, SURFACE as CARD_SURFACE, noting } from "./Note";
import { commentHeld } from "./commentFold";
import { shouldPromptForChanges } from "./requestChanges";
import { currencyCode, minorWords } from "./currency";
import { Money } from "./Money";
import { AskReceipt } from "./AskReceipt";
import { AskFiles } from "./AskFiles";
import { sameContent } from "./sameContent";
import { hasFeature } from "../features";
import { AnswerGlance, saysItAll, type Glance } from "./AnswerGlance";
import { allAskers, glanceOf, sendLabel, stateOf } from "./answerWords";
import { NoteChips, NoteClip, NotePicker, noteZone } from "./NoteAttach";
import { PageReview } from "./PageReview";
import { openNotesOf, revalidatePages } from "./pageCache";
import { VERDICT_KINDS, askPageIds, firstOpenPart, notesAnswer, notesText, reviewNotes, sendNotesLabel } from "./askReviewNotes";
import { askNotesFor } from "./askNotes";
import { AskNoteChips } from "./AskNotes";
import { ReviewBlocks, ScriptCard, blocksSummary, usePlaces } from "./ReviewBlocks";
import { AttachedStrip } from "./AskAttached";
import type { Program } from "./sweepApprove";
import { programsKey, scriptApproval } from "./sweepApprove";
import "./ask-view.css";
// The ask's shared parts (its project chip, its answer row, the dismissal's toast) are drawn from the boot chunk too, in
// a thread, on Home and in a hover card: their sheet comes with them, never only once the Inbox's chunk has loaded.
import "../design/asks-focus.css";
import "./ask-stage.css";
import { categoryOf, jobCommandWords, nativeStructured, pluginAsked, pluginPart, primaryLabel } from "./native";
import { OpenSource, ProjectTag, opensFrom, useSource } from "./Provenance";
import { asksMember } from "../model";
import { goingUp, sendable, touched } from "./ownPage";
import type { OwnQ } from "./ownPage";
import { leavesBehind, planBefore } from "./planOwn";
import type { PlanPage } from "./planOwn";
import { activePartIds, closesWith } from "./when";
import type { Value } from "./when";
import { AnsweredFiles, FileUpload } from "./FileUpload";
import { knownFile } from "./fileUploads";
import { filesLabel, storedFiles } from "./fileWords";
import { SKIP, approves, fileSendLabel, stagedValue } from "./rowAnswer";
import { SecretPart, isSecretPart } from "./SecretPart";
import { ComputerUsePart, isComputerUsePart } from "./ComputerUsePart";
import { SpendApprovalPart, VaultSpendPart, isLinkSpendPart } from "./SpendApprovalPart";
import { VaultUnlockPart } from "./VaultUnlockPart";
import { CardSavePart } from "./CardSavePart";
import { cardSaveDone } from "./cardSave";
import { unlockDone } from "./vaultUnlock";
import { isCardSavePart, isLockedSpendPart, isVaultUnlockPart } from "./vaultLocked";
import { AskItem } from "../settings/vaultItem";
import { ConnectPart, drawsAsConnect } from "./ConnectPart";
import { OutwardDraftPart, isOutwardDraftPart } from "./OutwardDraftPart";
import { PreflightApprovalPart, isPreflightPart } from "./PreflightApprovalPart";
import { CardApprovalPart } from "./CardApprovalPart";
import { drawsCardApproval } from "../chat/cardsData";
import { SecretLeasePart, isSecretLeasePart } from "./SecretLeasePart";
import { draftDone, sendFailed } from "./outwardDraft";
import { preflightDone, readPreflight } from "./preflightApproval";
import { leaseDoneLine } from "./secretLease";
import { REVIEW_FIRST } from "./quick";
import { connectAnswerLine } from "./connect";
import { cuaAnswerLine } from "../cua/access";
import { secretDoneWords, whoMid } from "./secretWords";
import { openAsk, openAskExpanded } from "./openAsk";
import { isPopoutWindow } from "../shell/popoutDesktop";
import "./ask-expand.css";
import { createProjectLabel, editedByMember, initialOf, isProjectSetup, modelAnswer, modelAnswerWords, setupMade } from "./askEdits";
import { armSetup, setupPlace } from "./setupPush";
import { ModelChoice } from "./ModelPart";
import { ProposalEditor, ProposalText, blocksBeside, editorShown, editsInPlace } from "./ProposalEditor";
import { ProposalCard } from "./ProposalCard";
import { cardKind } from "./proposalFacts";
import type { Placing } from "./proposalFacts";
import { BundlePreview, useBundle } from "./BundleReview";
import { answerOf, answerRows, answering as answeringRows } from "./answerRows";
import { answerEach, answerSpoken, answered } from "./answerSend";
import { agoSaid } from "../hive/agoSaid";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import "../i18n/catalogs/en/inbox";
import { joinFacts, joinList } from "../i18n/join";
import { localeNow } from "../i18n/current";
import { dayWords, timeWords } from "../i18n/timeWords";

// Kept by these names for the screens that draw the card too: how an answer goes is a module of its own (`answerSend.ts`),
// so a row's tick brings no card with it.
export { answer, answerEach, answerSpoken, answerStart, answered, joinNotes } from "./answerSend";
export type { NoteCarried } from "./answerSend";

/** Group names unique on the page: two cards of one ask (a list and a thread) never share a radio group. */
let groups = 0;
export const groupName = (base: string) => `${base}-${++groups}`;

/**
 * Whether a part may be answered in words: always in a thread's ask, which tells the thread the words; on an ask no
 * thread raised (a held routine, an item past its limit), only a part that asks for words, since nobody else reads
 * them.
 */
export function wordsTaken(ask: Row | null | undefined, part: Row): boolean {
  return !!str(ask?.thread) || str(spec(part).kind) === "text";
}

/** The gates whose ask carries its own "Deny" (Integrations B0, #10026): a Dismiss beside it would say the same twice. */
const DENY_GATES: ReadonlySet<string> = new Set(["integration_request_access"]);
const DENY = /^(deny|decline)$/i;

/**
 * Whether the card in a thread offers "Dismiss" (T1): an open ask, unless it already offers a way to say no that ends
 * it, a "Deny" of its own (`integration_request_access` and any choice that lists Deny or Decline). The asks a member
 * can only answer, or end with Dismiss, keep it.
 */
export function dismissable(ask: Row | null | undefined): boolean {
  if (!ask || str(ask.state) !== "open") return false;
  if (gatesOf(ask).some((gate) => DENY_GATES.has(gate)) || DENY_GATES.has(str(ask.kind))) return false;
  for (const p of (ask.parts as Row[] | undefined) ?? []) {
    if (p.answer) continue;
    const kind = str(spec(p).kind);
    if ((kind === "choice" || kind === "pick") && options(p).some((o) => DENY.test(str(o.id)) || DENY.test(str(o.label)))) return false;
  }
  return true;
}

/** Why an answer was not taken, where it was given. */
export function Refused(props: { why: string }): JSX.Element {
  return (
    <Show when={props.why}>
      <p class="ask-err" role="alert">
        <Ic i="i-fault" class="ic s" />
        <span>{props.why}</span>
      </p>
    </Show>
  );
}

const spec = (p: Row) => (p.spec ?? {}) as Row;

/** A choice's options, or a pick's list as options. */
export function options(p: Row): Row[] {
  const s = spec(p);
  if (s.kind === "choice") return (s.options as Row[] | undefined) ?? [];
  if (s.kind === "pick") return ((s.from as string[] | undefined) ?? []).map((f) => ({ id: f, label: f }) as Row);
  return [];
}

/** The line a part asks, where it has one. */
export function question(p: Row): string {
  const s = spec(p);
  if (s.kind === "approve") return actionWords(s.action) ? `${actionWords(s.action)}?` : "";
  return str(s.question);
}

/** The words that only say the title again (its case, its spacing and its end mark aside), or none at all. */
export function echoes(title: string, text: string): boolean {
  const norm = (t: string) => t.trim().replace(/\s+/g, " ").replace(/[?.!:]+$/, "").toLowerCase();
  return !norm(text) || norm(text) === norm(title);
}

/** Every block the ask shows (slice 3): its own, then each part's and each of its options', in order. */
export function blocksOf(ask: Row): unknown[] {
  const all = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
  const out = [...all(ask.blocks)];
  for (const p of (ask.parts as Row[] | undefined) ?? []) {
    out.push(...all(p.blocks));
    for (const o of options(p)) out.push(...all(o.blocks));
  }
  return out;
}

/**
 * Large (round 32): it brings pages or shows blocks, has several parts, or
 * runs past what a card holds. Every option carries its line of consequence,
 * so that alone does not make an ask large.
 */
export function large(ask: Row): boolean {
  if (((ask.attachments as Row[] | undefined) ?? []).length > 0) return true;
  // Blocks are read in full; on the record's own asks a part's and an option's are drawn on the card instead.
  if (ask.record_raised ? Array.isArray(ask.blocks) && ask.blocks.length > 0 : blocksOf(ask).length > 0) return true;
  const parts = (ask.parts as Row[] | undefined) ?? [];
  if (parts.length > 1) return true;
  // A plugin's ask holds every word of it on the card too, behind its own Technical details: nothing more to read.
  if (parts[0] && pluginPart(ask, parts[0])) return false;
  return words(ask) > LARGE;
}

const LARGE = 80;

function words(ask: Row): number {
  const bits: string[] = [str(ask.title)];
  for (const p of (ask.parts as Row[] | undefined) ?? []) {
    const s = spec(p);
    bits.push(question(p), str(s.does), str(s.where), str(s.undo), str(s.text), str(s.quoted), str(s.before), str(s.after), str(s.what));
    for (const o of options(p)) bits.push(str(o.label), str(o.consequence));
    for (const pr of (s.proofs as Row[] | undefined) ?? []) bits.push(str(pr.what));
  }
  return bits.join(" ").split(/\s+/).filter(Boolean).length;
}

/** Its words, its context's too, at 200 a minute: `2 min read`. */
export function readTime(ask: Row): number {
  const context = contextOf(ask).split(/\s+/).filter(Boolean).length;
  return Math.max(1, Math.ceil((words(ask) + context) / 200));
}

/** The field grows with its words, one line at least, up to 12 before it scrolls. */
export function grow(el: HTMLTextAreaElement) {
  el.style.height = "auto";
  el.style.height = `${Math.min(el.scrollHeight, 240)}px`;
  el.style.overflowY = el.scrollHeight > 240 ? "auto" : "hidden";
}

/** Whether a part's words may be spoken (a mic, a speech model hearing them): never a private or secret value's. */
export const speakable = (kind: unknown): boolean => kind !== "private" && kind !== "secret";

/**
 * An answer in words (16a's field of an ask): single-line input by default,
 * or an auto-growing multi-line textarea when `multiline` is true.
 * Opened from another kind's Answer in words, it has Cancel too.
 */
/**
 * Asked before any answer a part's controls send (`PartControls`): false holds the send back. The ask's own screen
 * passes one while its asker's update waits to be looked at (it shows the update instead) or a press came too soon
 * after the ask moved under the pointer (`focusQueue.ts`). Given the event that pressed, when there is one, and what the
 * press would answer: one that cannot be taken back waits longer (`recall.ts`), as does one that does not say. `final`:
 * what it does nobody takes back, whatever its part says (a pull request merged or reviewed at its forge).
 */
export type BeforeSend = (e?: Event, value?: { kind: string; options?: string[] }, final?: boolean) => boolean;

/**
 * Awaited once `beforeSend` lets a part answered by its own controls go, before its answer does: on the ask's own
 * screen, the earlier parts it waits on (its `when`) are answered first as they stand there; there and on the card, so is
 * whatever else the member typed or picked, where this answer closes the ask. `value`: the answer about to go, as a
 * condition reads it (never a secret's own value). Null once the part can be answered; else why not, in plain words, and
 * nothing of the part's own is sent.
 */
export type EnsureActive = (value: Value) => Promise<string | null>;

/**
 * Told by a part answered by its own controls in the call that sends its answer (`value`), with how it ends: "" or null
 * once the hub took it, else why not. The ask's own screen goes on to the next ask from it. `done`: it was carried out
 * somewhere else already (a pull request merged at its forge), so nothing here takes it back.
 */
export type OwnSent = (value: Value, going: Promise<string | null>, done?: boolean) => void;

export function Words(props: {
  ask: string;
  part: string;
  label: string;
  multiline?: boolean;
  hint?: string;
  onDone?: () => void;
  onCancel?: () => void;
  trail?: JSX.Element;
  beforeSend?: BeforeSend;
  ensureActive?: EnsureActive;
  onSent?: OwnSent;
  attach?: boolean;
  /** Whether its words may be spoken (a mic, a speech model hearing them): never a private or secret value's
   *  (`speakable`). Left out, no mic. */
  spoken?: boolean;
}): JSX.Element {
  let field: HTMLInputElement | HTMLTextAreaElement | undefined;
  const why = () => heldOf(props.ask, props.part).why ?? "";
  const [busy, setBusy] = createSignal(false);
  // Files and references go with the words as the comment's do (never with a private value's words).
  const attach = () => props.attach !== false;
  const going = () => noteGoing(heldOf(props.ask, props.part));
  const [said, setSaid] = createSignal("", { ownedWrite: true });
  const zone = noteZone({ ask: () => props.ask, part: () => props.part, disabled: () => !attach() || busy(), said: setSaid });
  // The Attach window sits after the form, never in it: Enter in its search never sends the words.
  const [picking, setPicking] = createSignal(false, { ownedWrite: true });
  // Spoken (never a private or secret value: its words never go to a speech model), the bar takes the field's row
  // over, the field kept, hidden, with what was typed. Its own gate (`spoken`), never the files' (`attach`).
  const spoken = () => props.spoken === true;
  const voice = useVoiceHost();
  const askRow = useRow("ask", () => props.ask);
  // The words are kept as typed, outside the card (`held.ts`): refused, they are in the field again, with why under it.
  // Emptied (the comment too), what is left is no longer spoken.
  const keep = (words: string) => hold(props.ask, props.part, words.trim() || heldOf(props.ask, props.part).note?.trim() ? { words, why: "" } : { words, why: "", dictated: undefined });
  const restore = (el: HTMLInputElement | HTMLTextAreaElement) => {
    field = el;
    el.value = heldOf(props.ask, props.part).words ?? "";
  };
  // Words that land while the field is hidden under the bar are measured once it is back.
  createEffect(voice.on, (on) => {
    if (!on && field instanceof HTMLTextAreaElement) grow(field);
  });
  const submit = async (e?: Event) => {
    const typed = field?.value.trim();
    // While the mic records or writes down, Enter belongs to the bar (Done): nothing is sent from under it.
    if (!typed || busy() || going() || voice.on()) return;
    if (props.beforeSend && !props.beforeSend(e, { kind: "text" })) return;
    setBusy(true);
    const [ask, part] = [props.ask, props.part];
    hold(ask, part, { words: field?.value ?? typed, open: true });
    if (props.ensureActive) {
      // Answering what it waits on can close the ask, which lets go of all its parts hold: these words, and what goes
      // with them, are put back before they are sent.
      const kept = heldNow(ask, part);
      const first = await props.ensureActive({ kind: "text", text: joinWords(typed, kept.note) });
      // Rewritten by its asker meanwhile: that stays said, and the words go with the revision read before it.
      const { changed, before } = heldNow(ask, part);
      hold(ask, part, { ...kept, ...(changed ? { changed, before } : {}), why: first ?? "" });
      if (first) {
        setBusy(false);
        return;
      }
    }
    // Words are the answer; a note typed beside the part before goes with them, never dropped.
    const text = joinWords(typed, heldNow(ask, part).note);
    const ends = answered(ask, part, { kind: "text", text });
    props.onSent?.({ kind: "text", text }, ends);
    const refused = await ends;
    setBusy(false);
    if (refused) {
      field?.focus();
      return;
    }
    props.onDone?.();
  };
  return (
    <>
    <form
      class="nt pc akna-z"
      data-drag={zone.over() ? "" : undefined}
      onSubmit={(e) => {
        e.preventDefault();
        void submit(e);
      }}
      onDragEnter={zone.onDragEnter}
      onDragOver={zone.onDragOver}
      onDragLeave={zone.onDragLeave}
      onDrop={zone.onDrop}
      onPaste={zone.onPaste}
    >
      <Show when={props.hint}>
        <p class="q ask-hint">{props.hint}</p>
      </Show>
      <div class={props.multiline ? "comp ml" : "comp sl"}>
        <div class={{ "comp-t": true, "vcb-rec": voice.on() }} data-voice-phase={voice.on() ? voice.phase() : undefined}>
          <Show
            when={props.multiline}
            fallback={<input type="text" aria-label={props.label} placeholder={props.label} ref={restore} onInput={(e) => (keep(e.currentTarget.value), voice.clearNotice())} />}
          >
            <textarea
              rows="3"
              aria-label={props.label}
              placeholder={props.label}
              ref={restore}
              onInput={(e) => (grow(e.currentTarget), keep(e.currentTarget.value), voice.clearNotice())}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                  e.preventDefault();
                  void submit(e);
                }
              }}
            />
          </Show>
          <Show when={spoken()}>
            <VoiceBar host={voice} field={() => field} />
          </Show>
        </div>
      </div>
      <Show when={spoken()}>
        <VoiceNotice host={voice} class="nt-vcw" />
      </Show>
      <Show when={attach()}>
        <NoteChips ask={props.ask} part={props.part} said={said()} back={() => field} disabled={busy()} />
      </Show>
      <div class={{ acts: true, "vcb-on": voice.on() }}>
        <button type="submit" class="btn pri" disabled={busy() || going() || voice.on()}>
          {going() ? NOTE_UPLOADING() : t("asks.w.send")}
        </button>
        <Show when={attach()}>
          <NoteClip ask={props.ask} part={props.part} disabled={busy()} said={setSaid} onOpen={() => setPicking(true)} />
        </Show>
        <Show when={spoken()}>
          <VoiceButton
            id={voice.mic}
            quiet
            onText={(w) => field && (insertAt(field, w), hold(props.ask, props.part, { dictated: true }), field.focus())}
            thread={str(askRow()?.thread) || undefined}
            project={str(askRow()?.project) || undefined}
            scoped
          />
        </Show>
        <Show when={props.onCancel}>
          <button
            type="button"
            class="btn"
            onClick={() => {
              // Put away, the words go; a note typed beside the part stays (and with none left, nothing is spoken).
              hold(props.ask, props.part, { words: undefined, open: false, why: "", ...wordsGone(props.ask, props.part) });
              props.onCancel?.();
            }}
          >
            {t("asks.w.cancel")}
          </button>
        </Show>
        {props.trail}
        <Refused why={why()} />
      </div>
    </form>
    <Show when={attach()}>
      <NotePicker ask={props.ask} part={props.part} open={picking()} onOpenChange={setPicking} said={setSaid} />
    </Show>
    </>
  );
}

/**
 * The member's notes that go with a part's answer on the card (`askReviewNotes.ts`): on the
 * part's own pages and what it brings, and (its first open part) on the pages the ask shows as a whole, as read for
 * this ask or later. Pages the ask shows that are older than it, and drawn nowhere, are read again.
 */
function useCardNotes(ask: () => string, askRow: () => Row | undefined, part: () => Row): () => number {
  createEffect(
    () => (askRow() ? ([askPageIds(askRow()), Number(askRow()!.rev ?? 0)] as const) : null),
    (got) => {
      if (got) revalidatePages(got[0], got[1]);
    },
  );
  return () => cardNotes(ask(), askRow(), part());
}

/** How many of them go with `part`'s answer now. */
function cardNotes(ask: string, a: Row | undefined, part: Row): number {
  const since = Number(a?.created_rev ?? 0);
  const all = (a?.parts as Row[] | undefined) ?? [];
  const now = activePartIds(all);
  const first = firstOpenPart(all, (id) => now.has(id));
  return reviewNotes(a, part, { pageNotes: (pg) => openNotesOf(pg, since) ?? 0, blockNotes: (p) => askNotesFor(ask, p).length, askWide: !first || str(first.id) === str(part.id) });
}

/**
 * A part's answer buttons. Add a note opens the note field above the row, and
 * every button sends the note with its answer.
 */
export function Acts(props: { ask: string; askRow?: Row; part: Row; first: boolean; onWords: () => void; trail?: JSX.Element; always?: boolean; words?: boolean; note?: boolean; wordsOnly?: boolean; beforeSend?: BeforeSend; ensureActive?: EnsureActive; onSent?: OwnSent }): JSX.Element {
  const id = () => str(props.part.id);
  const kind = () => str(spec(props.part).kind);
  // Add a comment: where a thread reads it. Left out, as Answer in words (a thread's ask card has the comment, not the words: #17930).
  const note = () => props.note ?? props.words !== false;
  /** The member's notes that go with this part's answer (`useCardNotes`). */
  const notes = useCardNotes(() => props.ask, () => props.askRow, () => props.part);
  /** A choice with notes waiting sends them, in words, before any option (`notesAnswer`). */
  const choiceNotes = () => kind() === "choice" && notes() > 0;
  /** What a yes reads as, as the part's own button names it. */
  /** A change's yes: what it makes, and for a proposed project, whether the member edited it ("Create project (edited)"). */
  const changeYes = () => (isProjectSetup(props.part) ? createProjectLabel(editedByMember(props.part, heldOf(props.ask, id()).edit)) : primaryLabel(props.part, t("asks.makeIt")));
  /** A `model` part's answer as it stands: the member's pick, else the suggestion; none while neither is there. */
  const modelValue = () => (kind() === "model" ? modelAnswer(props.part, heldOf(props.ask, id()).model) : null);
  const yesLabel = () => {
    const k = kind();
    if (k === "approve") return primaryLabel(props.part, t("asks.w.approve"));
    if (k === "change") return changeYes();
    return k === "sign_off" ? t("asks.signOff") : k === "draft" ? t("asks.w.send") : t("asks.w.approve");
  };
  // Why the hub refused, kept outside the row (`held.ts`): the row is drawn again after a refusal.
  const why = () => heldOf(props.ask, id()).why ?? "";
  const [busy, setBusy] = createSignal(false);
  // A file of the comment still on its way up holds every answer back.
  const going = () => noteGoing(heldOf(props.ask, id()));
  // A mic on this card (or sheet) records or writes down, its comment's or its words': nothing is
  // answered from under it (`dictatingIn`).
  let row: HTMLDivElement | undefined;
  const dictating = () => dictatingIn(row?.closest(CARD_SURFACE));
  const held = () => busy() || going() || dictating();
  /**
   * Answers with `value`; refused, the row stays and says why. `beforeSend` (the ask's own screen) can hold it back
   * first.
   */
  /** The ask these answer, as its card holds it. */
  const askNow = (): Row => props.askRow ?? { id: props.ask, parts: [props.part] };
  const act = async (value: Record<string, unknown>, e?: Event) => {
    if (busy() || dictating()) return;
    if (props.beforeSend && !props.beforeSend(e, value as { kind: string })) return;
    setBusy(true);
    // A yes to a proposed project goes on into its Project setup discussion (`setupPush.ts`).
    const push = armSetup(askNow(), [{ part: id(), value }]);
    const [ask, part] = [props.ask, id()];
    const first = await props.ensureActive?.(value as Value);
    if (first) hold(ask, part, { why: first });
    let refused = first ?? null;
    if (!refused) {
      const going = answered(ask, part, value);
      props.onSent?.(value as Value, going);
      refused = await going;
    }
    setBusy(false);
    if (!refused) void push?.land();
  };
  /**
   * A page's Request changes with nothing written asks what to change first (bugs/triage #41004): the card's comment
   * opens as What changes?, the caret in it; pressed again, it sends the no with whatever was written. Only where the
   * card takes a comment; elsewhere the no goes now, as before.
   */
  const requestChanges = (e: MouseEvent) => {
    const h = heldOf(props.ask, id());
    if (note() && takesNote(kind()) && shouldPromptForChanges({ notes: notes(), hasComment: commentHeld(h), composerOpen: noting(props.ask, id()) })) {
      // This part's own comment (each part is a `.pt`): never another part's.
      const surface = row?.closest(".pt") ?? row?.closest(CARD_SURFACE) ?? row?.parentElement ?? null;
      hold(props.ask, id(), { note: "" });
      flush();
      const field = surface?.querySelector<HTMLTextAreaElement>(".anote:not(.akp-req-f) > textarea");
      if (field) {
        field.placeholder = t("asks.whatChanges");
        field.setAttribute("aria-label", t("asks.whatChanges"));
        field.scrollIntoView({ block: "nearest" });
        field.focus({ preventScroll: true });
      }
      return;
    }
    void act({ kind: "no" }, e);
  };
  const words = () => (
    <Show when={props.words !== false}>
      <button type="button" class="lk" onClick={() => props.onWords()}>
        {t("asks.inWords")}
      </button>
    </Show>
  );
  // What Always grants is said under the row, and read with the button: an id for each place it is drawn.
  const scopeId = alwaysId();
  // The model picker's own id, made once for this place it is drawn (never anew on each read).
  const modelDrawn = alwaysId();
  const yes = (label: string, always = false) => (
    <>
      <button type="button" class={props.first ? "btn pri" : "btn"} disabled={held()} onClick={(e) => void act({ kind: "yes" }, e)}>
        {label}
      </button>
      {/* Only where a standing approval has something to cover: a gate, or one recipient. */}
      <Show when={always && props.always}>
        <button type="button" class="btn" disabled={held()} aria-describedby={scopeId} onClick={(e) => void act({ kind: "always", limits: {} }, e)}>
          {t("asks.always")}
        </button>
      </Show>
    </>
  );
  return (
    <>
    {/* A model is picked above its buttons, its suggestion already chosen. */}
    <Show when={kind() === "model"}>
      <ModelChoice ask={props.ask} part={props.part} id={`mp-${props.ask}-${id()}-${modelDrawn}`} disabled={held()} />
    </Show>
    <NoteField ask={props.ask} part={props.part} />
    <div class="acts" ref={(el: HTMLDivElement) => (row = el)}>
      <Switch fallback={words()}>
        {/* A secret is answered where its covered field is: the ask's own page. */}
        <Match when={kind() === "secret"}>
          <button type="button" class={props.first ? "btn pri" : "btn"} onClick={() => openAsk(props.ask)}>
            {t("asks.answer")}
          </button>
        </Match>
        {/* An outward draft, a pre-flight approval and a secret lease are answered on the ask's own page, by their own
            part: only Answer in words is offered here. */}
        {/* A share's approval has its buttons in its own part (`CardApprovalPart.tsx`). */}
        <Match when={REVIEW_FIRST.includes(kind()) || isLockedSpendPart(props.part) || props.wordsOnly}>{words()}</Match>
        {/* Computer use is set up where the machine's state and its actions are: the ask's own page. */}
        <Match when={kind() === "computer_use"}>
          <button type="button" class={props.first ? "btn pri" : "btn"} onClick={() => openAsk(props.ask)}>
            {t("asks.setUp")}
          </button>
        </Match>
        {/* Notes of the member's wait: sending them back is the main thing, and the yes steps down. */}
        <Match when={notes() > 0 && VERDICT_KINDS.has(kind())}>
          <button type="button" class={props.first ? "btn pri" : "btn"} disabled={held()} onClick={(e) => void act({ kind: "no" }, e)}>
            {sendNotesLabel(notes())}
          </button>
          <button
            type="button"
            class="btn"
            disabled={kind() === "draft" ? isSending(props.ask, id()) || going() || dictating() : held()}
            onClick={(e) => {
              if (kind() !== "draft") return void act({ kind: "yes" }, e);
              if (!props.beforeSend || props.beforeSend(e, { kind: "yes" })) void sendDraft(props.ask, props.part);
            }}
          >
            {yesLabel()}
          </button>
          {words()}
        </Match>
        <Match when={kind() === "model"}>
          <button type="button" class={props.first ? "btn pri" : "btn"} disabled={held() || !modelValue()} onClick={(e) => void act(modelValue()!, e)}>
            {t("asks.choose")}
          </button>
          {words()}
        </Match>
        <Match when={kind() === "approve"}>
          {yes(primaryLabel(props.part, t("asks.w.approve")), true)}
          <button type="button" class="btn" disabled={held()} onClick={(e) => void act({ kind: "no" }, e)}>
            {t("asks.w.decline")}
          </button>
          {words()}
        </Match>
        <Match when={kind() === "choice" || kind() === "pick"}>
          {/* Notes of the member's wait: sending them is the main thing, and no option is filled for them. */}
          <Show when={choiceNotes()}>
            <button type="button" class={props.first ? "btn pri" : "btn"} disabled={held()} onClick={(e) => void act({ kind: "text", text: notesText(heldOf(props.ask, id()).note) }, e)}>
              {sendNotesLabel(notes())}
            </button>
          </Show>
          <For each={options(props.part)}>
            {(o) => {
              const rec = () => !!props.part.recommended && props.part.recommended === o.id;
              return (
                <button
                  type="button"
                  class={props.first && rec() && !choiceNotes() ? "btn pri" : "btn"}
                  title={str(o.consequence) || undefined}
                  disabled={held()}
                  onClick={(e) => void act({ kind: "chosen", options: [str(o.id)] }, e)}
                >
                  {str(o.label) || str(o.id)}
                  <Show when={rec()}>
                    <span class="sr">{t("asks.recommendedSr")}</span>
                  </Show>
                </button>
              );
            }}
          </For>
          {words()}
        </Match>
        <Match when={kind() === "draft"}>
          <button
            type="button"
            class={props.first ? "btn pri" : "btn"}
            disabled={isSending(props.ask, id()) || going() || dictating()}
            onClick={(e) => {
              if (!props.beforeSend || props.beforeSend(e, { kind: "yes" })) void sendDraft(props.ask, props.part);
            }}
          >
            {t("asks.w.send")}
          </button>
          <button type="button" class="btn" disabled={held()} onClick={(e) => void act({ kind: "no" }, e)}>
            {t("asks.w.notNow")}
          </button>
          {words()}
        </Match>
        <Match when={kind() === "page"}>
          {yes(t("asks.w.approve"))}
          <button type="button" class="btn" disabled={held()} onClick={(e) => requestChanges(e)}>
            {t("asks.requestChanges")}
          </button>
          {words()}
        </Match>
        <Match when={kind() === "sign_off" || kind() === "change" || kind() === "spend"}>
          {/* A change offers Always only where the record would keep it (`canAlways`: a remote command under its key). */}
          {yes(kind() === "sign_off" ? t("asks.signOff") : kind() === "change" ? changeYes() : t("asks.w.approve"), kind() === "change")}
          <button type="button" class="btn" disabled={held()} onClick={(e) => void act({ kind: "no" }, e)}>
            {t("asks.w.notNow")}
          </button>
          {words()}
        </Match>
      </Switch>
      {/* A note only where a thread reads it; before the trail, so Dismiss stays last. */}
      <Show when={note()}>
        <NoteToggle ask={props.ask} part={props.part} />
      </Show>
      {props.trail}
      {/* Always is not offered while notes wait (they go back first): nor is what it grants said. */}
      <Show when={props.always && (kind() === "approve" || kind() === "change") && !(notes() > 0)}>
        <AlwaysScope id={scopeId} ask={props.ask} part={props.part} row={props.askRow} />
      </Show>
      <Show when={going()}>
        <p class="akb-up" role="status">
          {NOTE_UPLOADING()}
        </p>
      </Show>
      <Refused why={why()} />
    </div>
    </>
  );
}

/** Counts the places Always is drawn, so each says what it grants under its own id. */
let alwaysDrawn = 0;

/** A fresh id for one place Always is drawn, for its button's `aria-describedby` and its `AlwaysScope`. */
export const alwaysId = (): string => `alw-${++alwaysDrawn}`;

/**
 * What Always grants, on a line of its own under the answers (M9): every action behind the ask's gate, where the hub
 * says it holds, or every message to one recipient from where its key says (`alwaysScope`). Said before it is tapped.
 * `row`: the ask as the screen drawing it has it, until this device's copy does (an ask opened ahead of the copy's
 * sync): so Always never points its `aria-describedby` at a line not drawn. Once the copy has it, the copy's wins.
 */
export function AlwaysScope(props: { id: string; ask: string; part: Row; row?: Row }): JSX.Element {
  const copy = useRow("ask", () => props.ask);
  const ask = () => copy() ?? props.row;
  const project = useRow("project", () => alwaysLineProject(ask(), props.part));
  const contact = useRow("contact", () => sendTo(str(spec(props.part).action))?.contact ?? null);
  const machine = useRow("node", () => alwaysLineNode(ask(), props.part));
  return (
    <Show when={ask()}>
      {(a) => (
        <p class="ask-alw" id={props.id}>
          {alwaysScope(a(), props.part, str(project()?.name) || null, str(contact()?.name) || null, str(machine()?.name) || null)}
        </p>
      )}
    </Show>
  );
}

/**
 * A choice, or a pick from a list, on the card: every option a row with what it leads to, the recommended one picked
 * at first and named, any other picked instead with a tap; Choose sends what is picked.
 */
function Choose(props: { ask: string; askRow?: Row; part: Row; first: boolean; legend: string; onWords: () => void; trail?: JSX.Element; words?: boolean; note?: boolean; native?: boolean; thread?: string | null; beforeSend?: BeforeSend }): JSX.Element {
  const id = () => str(props.part.id);
  const s = () => spec(props.part);
  const several = () => (s().kind === "choice" ? !!s().several : s().at_most !== 1);
  const choices = createMemo(() => choicesOf(props.part));
  const rec = () => str(props.part.recommended) || null;
  const notes = useCardNotes(() => props.ask, () => props.askRow, () => props.part);
  /** Notes of the member's wait and nothing is picked by them: Choose sends the notes, in words (`notesAnswer`). */
  const sendsNotes = () => notesAnswer(props.part, heldOf(props.ask, id()), notes()) === "words";
  // What is picked is kept outside the card (`held.ts`), so a refused choice comes back as it was picked. The
  // recommendation is never picked over notes of the member's.
  const picked = () => heldOf(props.ask, id()).picked ?? (!sendsNotes() && rec() && choices().some((c) => c.id === rec()) ? [rec()!] : []);
  const why = () => heldOf(props.ask, id()).why ?? "";
  const name = groupName(`op-${props.ask}-${id()}`);
  const [busy, setBusy] = createSignal(false);
  const go = async (e?: Event) => {
    if ((!picked().length && !sendsNotes()) || busy()) return;
    if (props.beforeSend && !props.beforeSend(e, sendsNotes() ? { kind: "text" } : { kind: "chosen", options: picked() })) return;
    setBusy(true);
    await answered(props.ask, id(), sendsNotes() ? { kind: "text", text: notesText(heldOf(props.ask, id()).note) } : { kind: "chosen", options: picked() });
    setBusy(false);
  };
  return (
    <>
      <Options
        name={name}
        legend={props.legend}
        choices={choices()}
        recommended={rec()}
        picked={picked()}
        several={several()}
        onPick={(ids) => hold(props.ask, id(), { picked: ids, why: "" })}
        after={(option) => (
          // An option's blocks on the card on the record's own asks; any other ask's are read in full.
          <Show when={props.native}>
            <ReviewBlocks
              blocks={options(props.part).find((o) => str(o.id) === option)?.blocks}
              ask={props.ask}
              part={id()}
              thread={props.thread ?? null}
              id={`ob-${props.ask}-${id()}-${option}`}
              live
            />
          </Show>
        )}
      />
      <NoteField ask={props.ask} part={props.part} />
      <div class="acts">
        <button type="button" class={props.first ? "btn pri" : "btn"} disabled={(!picked().length && !sendsNotes()) || busy() || noteGoing(heldOf(props.ask, id()))} onClick={(e) => void go(e)}>
          {noteGoing(heldOf(props.ask, id())) ? NOTE_UPLOADING() : sendsNotes() ? sendNotesLabel(notes()) : several() && picked().length > 1 ? t("asks.chooseN", { n: picked().length }) : t("asks.choose")}
        </button>
        <Show when={props.words !== false}>
          <button type="button" class="lk" onClick={() => props.onWords()}>
            {t("asks.inWords")}
          </button>
        </Show>
        <Show when={props.note ?? props.words !== false}>
          <NoteToggle ask={props.ask} part={props.part} />
        </Show>
        {props.trail}
        <Refused why={why()} />
      </div>
    </>
  );
}

/**
 * A change as fields, when it reads as fields (a pill.dev setting's ask): each on its own row with what it would be,
 * and what it is now under it where that was said. Null when it is prose, which is said whole as it is.
 */
export function ChangeFields(props: { part: Row; id: string }): JSX.Element {
  const s = () => spec(props.part);
  const fields = createMemo(() => changeFields(str(s().before), str(s().after), str((s().of as Row | undefined)?.kind) === "setting"));
  return (
    <Show when={fields()}>
      {(f) => (
        <dl class="kv chf" id={props.id} aria-label={t("asks.requestedChanges")}>
          <Show when={f().now}>
            <div>
              <dt>{t("asks.now")}</dt>
              <dd>{f().now}</dd>
            </div>
          </Show>
          <For each={f().rows}>
            {(r) => (
              <div>
                <dt>{r.label}</dt>
                <dd>
                  <span>{r.after}</span>
                  <Show when={r.before && r.before !== r.after}>
                    <span class="chf-was">{t("asks.nowIs", { value: r.before })}</span>
                  </Show>
                </dd>
              </div>
            )}
          </For>
        </dl>
      )}
    </Show>
  );
}

/** Whether a change reads as fields: then it is shown as them. */
export function asFields(p: Row): boolean {
  const s = spec(p);
  return s.kind === "change" && changeFields(str(s.before), str(s.after), str((s.of as Row | undefined)?.kind) === "setting") !== null;
}

/**
 * An answer, as one line: the option chosen, or the first line of words. `action`: a sent draft's outward action, where it
 * is read, which alone says how the send went.
 */
export function decision(p: Row, action?: Row): { line: string; rest: string[]; dictated?: boolean } {
  const v = ((p.answer as Row | undefined)?.value ?? {}) as Row;
  const kind = str(v.kind);
  if (kind === "chosen") {
    const ids = (v.options as string[] | undefined) ?? [];
    const opts = options(p);
    return { line: joinList(ids.map((i) => str(opts.find((o) => o.id === i)?.label) || i)), rest: [] };
  }
  // Spoken words: the signature is the asker's to read, never a line of the answer (the mark says it instead).
  if (kind === "text") return wordsDecision(str(v.text));
  // Files: by what the hub kept of them, or before it has said (an answer drawn ahead of it), as uploaded here.
  if (kind === "files") {
    const files = storedFiles(v);
    return { line: filesLabel(files.map((f) => f.name || knownFile(f.id)?.name || "")), rest: [] };
  }
  const s = str(spec(p).kind);
  // Computer use: ready, as its machine said it (answered by itself), set up as the member said, or not now.
  if (s === "computer_use" && (kind === "yes" || kind === "no")) return { line: cuaAnswerLine(p.answer as Row | undefined), rest: [] };
  // A sign-in: signed in (verified, where a passing check answered it by itself), or not now.
  if (s === "connect" && (kind === "given" || kind === "yes" || kind === "no")) return { line: connectAnswerLine(p.answer), rest: [] };
  // An outward draft sent (or not), a pre-flight approval approved or declined, a secret lease as it stands now.
  if (s === "outward_draft" && (kind === "yes" || kind === "no")) return { line: draftDone(p, action).word, rest: [] };
  if (s === "preflight_approval" && (kind === "yes" || kind === "no")) return { line: preflightDone(p, readPreflight(spec(p))).word, rest: [] };
  if (s === "secret_lease" && (kind === "yes" || kind === "no")) return { line: leaseDoneLine(p), rest: [] };
  if (s === "vault_unlock" && (kind === "yes" || kind === "no")) return { line: unlockDone(p.answer).word, rest: [] };
  if (s === "card_save" && (kind === "yes" || kind === "no")) return { line: cardSaveDone(p.answer).word, rest: [] };
  // Said yes to and not made: it could no longer be, by the time its yes came (`PartAnswer::lapsed`).
  if ((kind === "yes" || kind === "always") && (p.answer as Row | undefined)?.lapsed) return { line: t("asks.notMade"), rest: [] };
  if (kind === "yes") return { line: s === "draft" ? t("asks.sent") : s === "sign_off" ? t("asks.signedOff") : t("asks.approved"), rest: [] };
  if (kind === "always") return { line: t("asks.approvedOn"), rest: [] };
  if (kind === "no") return { line: s === "approve" ? t("asks.declined") : s === "page" ? t("asks.sentBack") : t("asks.w.notNow"), rest: [] };
  if (kind === "skipped") return { line: t("asks.skipped"), rest: [] };
  // A secret: the name it is kept under and how (`how_kept`), never its value.
  if (s === "secret") return { line: secretDoneWords(p), rest: [] };
  // A model picked: its name and effort, or Use default (never "Given").
  if (kind === "model") return { line: modelAnswerWords(v) || t("asks.useDefault"), rest: [] };
  return { line: t("asks.given"), rest: [] };
}

const at = (ms: unknown) => (typeof ms === "number" ? new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false }) : "");

/**
 * When an answer was given, read later on the ask's own screen: its time today (`09:14`), with its day on another
 * (`8 Dec, 09:14`), and its year in another year (`8 Dec 2025, 09:14`).
 */
export function answeredAt(ms: unknown, now: number = Date.now()): string {
  if (typeof ms !== "number") return "";
  const d = new Date(ms);
  const today = new Date(now);
  const time = at(ms);
  if (d.toDateString() === today.toDateString()) return time;
  const other = d.getFullYear() !== today.getFullYear();
  const say = timeWords(localeNow());
  if (say) return `${dayWords(say, d, other)} ${time}`;
  const day = d.toLocaleDateString([], { day: "numeric", month: "short", ...(other ? { year: "numeric" } : {}) });
  return `${day}, ${time}`;
}

/**
 * A proposed project the member said yes to: into its Project setup discussion, where its Hive settles the rest with
 * them. The project itself where no discussion is known (made by an older hub, and none on its row).
 */
function OpenSetup(props: { part: Row }): JSX.Element {
  const made = createMemo(() => setupMade(props.part));
  const project = useRow("project", () => (made() && !made()!.thread ? made()!.project : null));
  const to = () => {
    const m = made();
    return m && { project: m.project, thread: m.thread ?? (str(project()?.setup_thread) || null) };
  };
  return (
    <Show when={to()}>
      {(m) => (
        <p class="aki-go">
          <a class="btn pri" href={hashOf(setupPlace(m()))}>
            {m().thread ? t("asks.openSetup") : t("asks.openProject")}
          </a>
        </p>
      )}
    </Show>
  );
}

/** The sent answer: its decision line, the note given with it, then its reasons and conditions folded. */
export function Decided(props: { part: Row; key: string; full?: boolean; line?: string }): JSX.Element {
  const d = createMemo(() => decision(props.part));
  // On the ask's own screen an answer in words is read whole, as it was written, never folded under Why.
  const whole = () => {
    const v = ((props.part.answer as Row | undefined)?.value ?? {}) as Row;
    // Each line as it was typed: a single line break is kept, as Markdown alone would join the lines.
    return props.full && str(v.kind) === "text" ? readDictationSignature(str(v.text)).text.trim().replace(/\r?\n/g, "  \n") : "";
  };
  const [open, setOpen] = createSignal(false);
  /** The answer's value when it is files: drawn as chips that download them. */
  const files = () => {
    const v = ((props.part.answer as Row | undefined)?.value ?? {}) as Row;
    return str(v.kind) === "files" ? v : null;
  };
  const numbered = /^\d+[.)]\s*/;
  const why = () => d().rest.filter((l) => !numbered.test(l));
  const terms = () => d().rest.filter((l) => numbered.test(l)).map((l) => l.replace(numbered, ""));
  const by = () => {
    const a = (props.part.answer ?? {}) as Row;
    const who = a.by && a.by === status()?.member ? t("asks.w.you") : a.hive ? "Hive" : "";
    return joinFacts([who, props.full ? answeredAt(a.at) : at(a.at)].filter(Boolean));
  };
  const fold = () => {
    const n = terms().length;
    const c = n ? (n === 1 ? t("asks.condition") : t("asks.conditions", { n })) : "";
    return why().length ? (c ? t("asks.whyAnd", { conditions: c }) : t("asks.why")) : cap(c);
  };
  const id = () => `wo-${props.key}`;
  return (
    <Show
      when={!whole()}
      fallback={
        <>
          <p class="dec">
            <b>{t("asks.answer")}</b>
            <Show when={by()}>
              <span class="q num">{by()}</span>
            </Show>
          </p>
          <MdWords text={whole()} id={`aw-${props.key}`} class="akm dec-w" />
          <Show when={d().dictated}>
            <div class="dec-d">
              <DictatedBadge class="me-dict-s" />
            </div>
          </Show>
          <SavedNote part={props.part} id={`an-${props.key}`} />
        </>
      }
    >
      <p class="dec">
        {/* Files are named on their own chips under it: the line only says they went. */}
        <b>{files() ? t("asks.uploaded") : (props.line ?? d().line)}</b>
        <Show when={by()}>
          <span class="q num">{by()}</span>
        </Show>
      </p>
      <Show when={files()}>{(v) => <AnsweredFiles value={v()} id={`af-${props.key}`} />}</Show>
      <Show when={d().dictated}>
        <div class="dec-d">
          <DictatedBadge class="me-dict-s" />
        </div>
      </Show>
      <SavedNote part={props.part} id={`an-${props.key}`} />
      <OpenSetup part={props.part} />
      <Show when={d().rest.length > 0}>
        <button type="button" class="fold" aria-expanded={open() ? "true" : "false"} aria-controls={id()} onClick={() => setOpen(!open())}>
          <Ic i="i-chev" class="ic s" />
          {fold()}
        </button>
        <Show when={open()}>
          <div class="lgy" id={id()}>
            <Show when={why().length}>
              <h4>{t("asks.why")}</h4>
              <For each={why()}>{(l) => <p>{l}</p>}</For>
            </Show>
            <Show when={terms().length}>
              <h4>{t("asks.conditionsName")}</h4>
              <ol class="lgk">
                <For each={terms()}>
                  {(l, i) => (
                    <li>
                      <span class="n">{i() + 1}</span>
                      <span>{l}</span>
                    </li>
                  )}
                </For>
              </ol>
            </Show>
          </div>
        </Show>
      </Show>
    </Show>
  );
}

const KINDS = (): Record<string, string> => ({
  choice: t("asks.kind.choice"),
  approve: t("asks.kind.approval"),
  draft: t("asks.kind.draft"),
  sign_off: t("asks.kind.signOff"),
  text: t("asks.inWords"),
  spend: t("asks.kind.spend"),
  vault_unlock: t("asks.kind.unlock"),
  card_save: t("asks.kind.cardSave"),
  pick: t("asks.kind.pick"),
  change: t("asks.kind.change"),
  private: t("asks.kind.private"),
  secret: t("asks.kind.secret"),
  connect: t("asks.kind.key"),
  page: t("asks.deliverable"),
  file: t("asks.kind.file"),
});

/** The kind of an ask, by its first part: said at the end of its title, never drawn (a mark there read as a button beside Copy ID, an Approval's as its Approve). */
function Kind(props: { ask: Row }): JSX.Element {
  const k = () => KINDS()[str(spec(((props.ask.parts as Row[] | undefined) ?? [])[0] ?? {}).kind)];
  return (
    <Show when={k()}>
      {(k) => (
        <span class="hx">
          <span class="sr">{k()}</span>
        </span>
      )}
    </Show>
  );
}

/** Said where a private part is answered in words: the words are kept, as the value is not. */
export const PRIVATE_HINT = (): string => t("asks.privateHint");

/**
 * Watches a part for its asker rewriting it (slice 3b, `held.ts` `seenRev`): drawn again at a higher `updated_rev`, it
 * is marked changed and what was picked of options it no longer offers is dropped, so an answer goes with the revision
 * read before and is refused until it is looked at. Wherever a part is answered: the card, the ask's own screen.
 */
export function trackRewrite(ask: () => string, part: () => Row): void {
  // Drawn out of sight (an ask made ready for its turn), its words are read by no one: that is no first read of it.
  const parked = useParked();
  createEffect(
    () => [ask(), str(part().id), Number(part().updated_rev ?? 0), offersOf(part()), parked()] as const,
    ([a, p, rev, options, away]) => seenRev(a, p, rev, options, !away),
  );
}

/** The same watch for a part that is a line of a short card's summary, whose card says "Updated": it is read on the ask before it is sent. */
function LineWatch(props: { ask: string; part: Row }): JSX.Element {
  trackRewrite(() => props.ask, () => props.part);
  return null;
}

/** Said on a part rewritten since it was read, until its answer is edited, sent or this is dismissed. */
export function Rewritten(props: { ask: string; part: Row }): JSX.Element {
  const id = () => str(props.part.id);
  return (
    <Show when={!props.part.answer && heldOf(props.ask, id()).changed}>
      {/* Only the words are a live region: Dismiss, in one, would never be made inert behind a modal. */}
      <p class="apchg">
        <span role="status">{t("asks.partUpdated")}</span>
        <button type="button" class="ib" aria-label={t("asks.w.dismiss")} onClick={() => dismissChanged(props.ask, id(), Number(props.part.updated_rev ?? 0))}>
          <Ic i="i-x" class="ic s" />
        </button>
      </p>
    </Show>
  );
}

/**
 * A part answered by its own controls (a private value, computer use) on the ask's own screen: watched for its asker
 * rewriting it and said changed above them, as the card's `Part` does, so the rewrite is shown before the first press.
 */
export function RewriteWatch(props: { ask: string; part: Row }): JSX.Element {
  trackRewrite(() => props.ask, () => props.part);
  return <Rewritten ask={props.ask} part={props.part} />;
}

/**
 * What answers an open part: words for a part that asks for them, a choice's rows and Choose, else its buttons, with
 * Answer in words opening a field in their place. Notes on what the ask brings, waiting on the part, come first. The
 * card's, and the ask's own screen's.
 */
export function PartControls(props: { ask: string; askRow?: Row; title: string; part: Row; first: boolean; always: boolean; words: boolean; note?: boolean; trail?: () => JSX.Element; native?: boolean; thread?: string | null; wordsOnly?: boolean; beforeSend?: BeforeSend; ensureActive?: EnsureActive; onSent?: OwnSent }): JSX.Element {
  const s = () => spec(props.part);
  const note = () => props.note ?? props.words;
  const id = () => str(props.part.id);
  // Open, or left open when an answer in words was refused and the card drawn again (`held.ts`).
  const [open, setOpen] = createSignal(false);
  const words = () => open() || !!heldOf(props.ask, id()).open;
  const setWords = (on: boolean) => {
    setOpen(on);
    if (!on && heldOf(props.ask, id()).open) hold(props.ask, id(), { open: false });
  };
  // The same guard wherever a part is answered (the card, the ask's own screen): rewritten since it was read, its
  // answer goes with the revision read before until it is looked at.
  trackRewrite(() => props.ask, () => props.part);
  return (
    <>
      {/* Notes on what the ask brings, waiting on this part: once, whatever answers it. */}
      <AskNoteChips ask={props.ask} part={id()} />
      <Switch fallback={<Acts ask={props.ask} askRow={props.askRow} part={props.part} first={props.first} always={props.always} words={props.words} note={note()} onWords={() => setWords(true)} trail={props.trail?.()} wordsOnly={props.wordsOnly} beforeSend={props.beforeSend} ensureActive={props.ensureActive} onSent={props.onSent} />}>
        {/* A text part that starts filled: its proposal, edited in place, is the answer. */}
        <Match when={s().kind === "text" && initialOf(props.part)}>
          <ProposalAnswer ask={props.ask} part={props.part} first={props.first} trail={props.trail?.()} beforeSend={props.beforeSend} />
        </Match>
        <Match when={s().kind === "text"}>
          <Words ask={props.ask} part={id()} label={t("asks.answer")} multiline={Boolean(s().multiline)} trail={props.trail?.()} beforeSend={props.beforeSend} spoken={speakable(s().kind)} />
        </Match>
        <Match when={words()}>
          <Words
            ask={props.ask}
            part={id()}
            label={t("asks.answer")}
            hint={s().kind === "private" ? PRIVATE_HINT() : undefined}
            attach={s().kind !== "private"}
            spoken={speakable(s().kind)}
            onDone={() => setWords(false)}
            onCancel={() => setWords(false)}
            trail={props.trail?.()}
            beforeSend={props.beforeSend}
            onSent={props.onSent}
            ensureActive={props.ensureActive}
          />
        </Match>
        <Match when={s().kind === "file"}>
          <FileAnswer ask={props.ask} part={props.part} first={props.first} words={props.words} note={note()} onWords={() => setWords(true)} trail={props.trail?.()} beforeSend={props.beforeSend} />
        </Match>
        <Match when={(s().kind === "choice" || s().kind === "pick") && choicesOf(props.part).length > 0 && !props.wordsOnly}>
          <Choose ask={props.ask} askRow={props.askRow} part={props.part} first={props.first} legend={question(props.part) || props.title} words={props.words} note={note()} onWords={() => setWords(true)} trail={props.trail?.()} native={props.native} thread={props.thread} beforeSend={props.beforeSend} />
        </Match>
      </Switch>
    </>
  );
}

/** Counts the places a text proposal is drawn, so each has ids of its own. */
let proposalDrawn = 0;

/**
 * A `text` part that starts filled (`initial`), on the card: its proposal to edit in place,
 * and Send answer with it as it reads now. Refused, the words stay as the member left them, and why is said under it.
 */
function ProposalAnswer(props: { ask: string; part: Row; first: boolean; trail?: JSX.Element; beforeSend?: BeforeSend }): JSX.Element {
  const id = () => str(props.part.id);
  const [busy, setBusy] = createSignal(false);
  const text = () => (heldOf(props.ask, id()).words ?? initialOf(props.part)).trim();
  const pid = `pa-${++proposalDrawn}`;
  const go = async (e?: Event) => {
    if (busy() || !text()) return;
    if (props.beforeSend && !props.beforeSend(e, { kind: "text" })) return;
    setBusy(true);
    await answered(props.ask, id(), { kind: "text", text: text() });
    setBusy(false);
  };
  return (
    <>
      <ProposalText ask={props.ask} part={props.part} id={pid} disabled={busy()} />
      <div class="acts">
        <button type="button" class={props.first ? "btn pri" : "btn"} disabled={busy() || !text()} onClick={(e) => void go(e)}>
          {t("asks.sendAnswer")}
        </button>
        {props.trail}
        <Refused why={heldOf(props.ask, id()).why ?? ""} />
      </div>
    </>
  );
}

/** Counts the places a `file` part's control is drawn, so each has ids of its own. */
let fileDrawn = 0;

/**
 * A `file` part's answer on the card: the upload control, a comment beside the files, and
 * Send once a file is up (held while one is still going). Answer in words opens a field in its place; the files
 * uploaded stay held for when it is put away.
 */
function FileAnswer(props: { ask: string; part: Row; first: boolean; words: boolean; note?: boolean; onWords: () => void; trail?: JSX.Element; beforeSend?: BeforeSend }): JSX.Element {
  const id = () => str(props.part.id);
  const h = () => heldOf(props.ask, id());
  const files = () => h().files ?? [];
  // The part's own files, or the comment's, still on their way up: Send waits for both.
  const uploading = () => (h().uploading ?? 0) > 0 || noteGoing(h());
  const [busy, setBusy] = createSignal(false);
  const fid = `fu-${++fileDrawn}`;
  const go = async (e?: Event) => {
    if (busy() || uploading() || !files().length) return;
    if (props.beforeSend && !props.beforeSend(e, { kind: "files" })) return;
    setBusy(true);
    await answered(props.ask, id(), { kind: "files", files: files().map((f) => f.id) });
    setBusy(false);
  };
  return (
    <>
      <FileUpload ask={props.ask} part={props.part} id={fid} disabled={busy()} />
      <NoteField ask={props.ask} part={props.part} />
      <div class="acts">
        <button type="button" class={props.first ? "btn pri" : "btn"} disabled={busy() || uploading() || !files().length} onClick={(e) => void go(e)}>
          {uploading() ? t("asks.uploading") : fileSendLabel(files().length)}
        </button>
        <Show when={props.words}>
          <button type="button" class="lk" onClick={() => props.onWords()}>
            {t("asks.inWords")}
          </button>
        </Show>
        <Show when={props.note ?? props.words}>
          <NoteToggle ask={props.ask} part={props.part} />
        </Show>
        {props.trail}
        <Refused why={h().why ?? ""} />
      </div>
    </>
  );
}

function Part(props: { ask: string; askRow?: Row; title: string; part: Row; first: boolean; big: boolean; live: boolean; pending?: boolean; always: boolean; words: boolean; note?: boolean; trail?: () => JSX.Element; watch?: () => unknown; thread?: string | null; native?: boolean; placing?: Placing; onTerms?: (told: boolean) => void; ensureActive?: EnsureActive; onEl?: (el: HTMLElement) => void }): JSX.Element {
  const s = () => spec(props.part);
  const id = () => str(props.part.id);
  /** A spend (its lead is `Money`: the amount is never left out) has no words of its own here. */
  const body = () => str(s().what) || str(s().after);
  // The record's own blocks stand for the part's words (`native.ts`).
  const nat = () => nativeStructured({ record_raised: !!props.native }, props.part);
  /** A proposed rule or role: its own card says all of it, read or edited. */
  const card = createMemo(() => cardKind({ record_raised: !!props.native }, props.part) !== null);
  // Rewritten by its asker since it was drawn: what was typed or picked is kept, marked to be checked.
  trackRewrite(() => props.ask, () => props.part);
  return (
    <Show
      when={!isSecretPart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <SecretPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading="h4" live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!isComputerUsePart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <ComputerUsePart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading={false} live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!isLinkSpendPart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <SpendApprovalPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading={false} live={props.live} checks={props.live || (!!props.part.answer && !!props.askRow && asksMember(props.askRow))} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!drawsAsConnect(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <ConnectPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading={false} live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!isOutwardDraftPart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <OutwardDraftPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading={false} live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!isPreflightPart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <PreflightApprovalPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading={false} live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!drawsCardApproval(props.part) || !!props.part.answer || !props.live || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <CardApprovalPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline trail={props.trail?.()} onTerms={props.onTerms} />
        </div>
      }
    >
    <Show
      when={!isSecretLeasePart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <SecretLeasePart ask={props.askRow ?? { id: props.ask }} part={props.part} inline heading={false} live={props.live} manage={props.live || !!props.part.answer} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!isVaultUnlockPart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <VaultUnlockPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!isCardSavePart(props.part) || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <CardSavePart ask={props.askRow ?? { id: props.ask }} part={props.part} inline live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <Show
      when={!isLockedSpendPart(props.part) || !props.live || props.pending}
      fallback={
        <div class="pt">
          <Rewritten ask={props.ask} part={props.part} />
          <VaultSpendPart ask={props.askRow ?? { id: props.ask }} part={props.part} inline live={props.live} ensureActive={props.ensureActive} trail={props.trail?.()} />
        </div>
      }
    >
    <div class={{ pt: true, apend: !!props.pending }} ref={(el: HTMLElement) => props.onEl?.(el)}>
      <Rewritten ask={props.ask} part={props.part} />
      {/* A spend naming a vault card (VC-3): the card as a badge, its brand, last four and label. */}
      <Show when={str(s().kind) === "spend" && str(s().card)}>
        <p class="vt-spend-l">
          <AskItem name={str(s().card)} kind="card" />
        </p>
      </Show>
      {/* Shown by an option picked above and not yet sent: read now, answered once that answer is in. */}
      <Show when={props.pending && question(props.part)}>
        <MdWords text={question(props.part)} id={`q-${props.ask}-${id()}`} class={props.big ? "lq akm" : "akm"} />
      </Show>
      {/* An optional question left blank on an ask answered already, as the ask's own page reads it. */}
      <Show when={!props.part.answer && !props.live && !props.pending && !!props.askRow}>
        <Show when={question(props.part)}>
          <MdWords text={question(props.part)} id={`q-${props.ask}-${id()}`} class={props.big ? "lq akm" : "akm"} />
        </Show>
        <Show when={str(props.askRow?.state) === "answered"}>
          <p class="q">{t("asks.notAnswered")}</p>
        </Show>
      </Show>
      <Show when={!props.part.answer} fallback={<Decided part={props.part} key={`${props.ask}-${id()}`} line={drawsCardApproval(props.part) ? shareSaid(props.part, !!str(props.askRow?.project)) : undefined} />}>
        <Show when={props.live && !props.pending}>
          {/* On the record's own asks, what the part would do as blocks, drawn here: they stand for its plain words
              (`nat`), whole under "Full change", unless one was cut, when the words are drawn as well. Its fields open,
              what they don't edit reads under them instead, as on Inbox's page. */}
          <Show when={!card() && props.native && blocksBeside(props.ask, props.part) && !editorShown(props.ask, props.part)}>
            <ReviewBlocks blocks={props.part.blocks} ask={props.ask} part={id()} thread={props.thread ?? null} id={`pb-${props.ask}-${id()}`} live={props.live} watch={props.watch} plugin={pluginPart({ record_raised: !!props.native }, props.part)} />
          </Show>
          <Switch>
            <Match when={s().kind === "approve" && !props.big && !nat()}>
              <dl class="kv">
                <For each={[[t("asks.does"), s().does], [t("asks.where"), s().where], [t("asks.undoHow"), s().undo]].filter(([, v]) => str(v))}>
                  {([t, v]) => (
                    <div>
                      <dt>{str(t)}</dt>
                      <dd>
                        <MdWords text={str(v)} id={`ap-${props.ask}-${id()}-${str(t)}`} class="akm" />
                      </dd>
                    </div>
                  )}
                </For>
              </dl>
            </Match>
            {/* What a yes spends, before who and what for: nothing else it says ever stands in for the amount. */}
            <Match when={s().kind === "spend"}>
              <Money amount={typeof s().amount === "number" ? minorWords(s().amount as number, currencyCode(s().currency)) : ""} to={str(s().vendor)} often={str(s().how_often)} item={str(s().item)} />
            </Match>
            <Match when={question(props.part)}>
              <Show when={!echoes(props.title, question(props.part))}>
                <MdWords text={question(props.part)} id={`q-${props.ask}-${id()}`} class={props.big ? "lq akm" : "akm"} />
              </Show>
            </Match>
            <Match when={s().kind === "draft"}>
              <Show when={str(s().quoted)}>
                <blockquote class="qt">
                  <MdWords text={str(s().quoted)} id={`qt-${props.ask}-${id()}`} class="akm" />
                </blockquote>
              </Show>
              <p class="q">{t("asks.to", { who: str(s().recipient) })}</p>
              <DraftEditor ask={props.ask} part={props.part} class="dr" label={t("asks.draftTo", { who: str(s().recipient) })} />
            </Match>
            <Match when={s().kind === "page" && str(s().page)}>
              <PageReview page={str(s().page)} id={`pg-${props.ask}-${id()}`} live watch={props.watch} ask={props.ask} noteTo={{ kind: "ask", ask: props.ask, part: id() }} />
            </Match>
            <Match when={card()}>
              <ProposalCard ask={props.ask} row={props.askRow} part={props.part} id={`pe-${props.ask}-${id()}`} thread={props.thread ?? null} live disabled={!!props.pending} head={4} placing={props.placing} />
            </Match>
            {/* A proposal the member may change before confirming: its fields, edited in place. */}
            <Match when={editorShown(props.ask, props.part)}>
              <ProposalEditor ask={props.ask} part={props.part} id={`pe-${props.ask}-${id()}`} disabled={!!props.pending} />
            </Match>
            <Match when={asFields(props.part) && !nat()}>
              <ChangeFields part={props.part} id={`bd-${props.ask}-${id()}`} />
            </Match>
            <Match when={s().kind === "change" && nat()}>{null}</Match>
            <Match when={s().kind === "change" && body()}>
              {/* A change is said whole and as plain text: it scrolls when long, and no markup can hide a word of what is approved. */}
              <p class="akm chg" id={`bd-${props.ask}-${id()}`} tabindex="0" role="region" aria-label={t("asks.requestedChanges")}>
                <ChangeWords part={props.part} words={body()} />
              </p>
            </Match>
            <Match when={body() && !echoes(props.title, body())}>
              <MdWords text={body()} id={`bd-${props.ask}-${id()}`} class="akm" />
            </Match>
          </Switch>
          {/* The open editor first, then the blocks its fields don't edit (a role's grants, a routine's schedule). */}
          <Show when={!card() && props.native && editorShown(props.ask, props.part) && blocksBeside(props.ask, props.part)}>
            <ReviewBlocks blocks={props.part.blocks} ask={props.ask} part={id()} thread={props.thread ?? null} id={`pb-${props.ask}-${id()}`} live={props.live} watch={props.watch} plugin={pluginPart({ record_raised: !!props.native }, props.part)} />
          </Show>
          <Show when={!card() && nat() && !editorShown(props.ask, props.part)}>
            <FullWords part={props.part} />
          </Show>
          {/* A proposal read as the record drew it: Edit opens its fields in place. */}
          <Show when={!card() && editsInPlace(props.part) && !editorShown(props.ask, props.part)}>
            <ProposalEditor ask={props.ask} part={props.part} id={`pe-${props.ask}-${id()}`} disabled={!!props.pending} />
          </Show>
          <PartControls ask={props.ask} askRow={props.askRow} title={props.title} part={props.part} first={props.first} always={props.always} words={props.words} note={props.note} trail={props.trail} native={props.native} thread={props.thread} ensureActive={isOwnPart(props.part) ? props.ensureActive : undefined} />
        </Show>
      </Show>
    </div>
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
  );
}

/** Whether an ask may still take an answer on its card once it is answered: an optional part of its own controls is open. */
export function mayAnswerLate(ask: Row): boolean {
  return asksMember(ask) && ((ask.parts as Row[] | undefined) ?? []).some((p) => p.required === false && isOwnPart(p) && !p.answer);
}

/** Whether an answered ask still has a part with controls of its own to answer, asked under its answers (`lateOwnPart`). */
function hasLate(ask: Row): boolean {
  const parts = (ask.parts as Row[] | undefined) ?? [];
  const asked = activePartIds(parts);
  return parts.some((p) => lateOwnPart(ask, p, asked));
}

/** A change said in plain words. A command it would run is set as code, as it will run; the lines after it say where. */
function ChangeWords(props: { part: Row; words: string }): JSX.Element {
  return (
    <Show when={jobCommandWords(props.part, props.words)} fallback={props.words}>
      {(j) => (
        <>
          <code class="akcmd">{j().command}</code>
          {j().rest ? `\n${j().rest}` : ""}
        </>
      )}
    </Show>
  );
}

/**
 * On the record's own asks, whose blocks stand for the part's words (`native.ts`): the words themselves, whole, a tap
 * away under "Full change" or "Full text". The card's and the ask's own screen's. None on a plugin's ask, whose
 * technical details hold every one of them (`PluginAsk.tsx`).
 */
export function FullWords(props: { part: Row }): JSX.Element {
  return (
    <Show when={!pluginAsked(props.part)}>
      <WholeWords part={props.part} />
    </Show>
  );
}

function WholeWords(props: { part: Row }): JSX.Element {
  const s = () => spec(props.part);
  return (
    <details class="ak-raw">
      <summary>
        <span>{s().kind === "change" ? t("asks.fullChange") : t("asks.fullText")}</span>
        <Ic i="i-down" class="ic s ak-raw-c" />
      </summary>
      <Show
        when={s().kind === "change"}
        fallback={
          <dl class="kv">
            <For each={[[t("asks.does"), s().does], [t("asks.where"), s().where], [t("asks.undoHow"), s().undo]].filter(([, v]) => str(v))}>
              {([t, v]) => (
                <div>
                  <dt>{str(t)}</dt>
                  <dd class="akm chg">{str(v)}</dd>
                </div>
              )}
            </For>
          </dl>
        }
      >
        <dl class="kv">
          <Show when={str(s().before)}>
            <div>
              <dt>{t("asks.now")}</dt>
              <dd class="akm chg">{str(s().before)}</dd>
            </div>
          </Show>
          <div>
            <dt>{t("asks.then")}</dt>
            <dd class="akm chg">
              <ChangeWords part={props.part} words={str(s().after)} />
            </dd>
          </div>
        </dl>
      </Show>
    </details>
  );
}


/**
 * The script approval card inside the thread that proposed it (N5): N4's card, every program readable word for word,
 * with its bar in the flow. "Approve and turn on" is on from the start (reading the programs is never required); it
 * sends the same answer as Needs you does (`answered`, `ask.answer`), so the ask is answered the same from either place.
 * The card is drawn afresh when the programs change.
 */
function ScriptPart(props: { ask: string; part: Row; routine: Row; programs: Program[]; project: string | null; asker: string; note?: boolean; trail?: () => JSX.Element }): JSX.Element {
  const places = usePlaces(() => props.project);
  const pid = () => str(props.part.id);
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const why = () => str(heldOf(props.ask, pid()).why);
  // A file of the comment still on its way up holds the answer back, as on every other part (`Acts`).
  const going = () => noteGoing(heldOf(props.ask, pid()));
  const cardKey = createMemo(() => programsKey(props.programs));
  const id = `ask-${props.ask}-sc`;
  const submit = async (verdict: "yes" | "no") => {
    if (busy() || going()) return;
    setBusy(true);
    await answered(props.ask, pid(), { kind: verdict });
    setBusy(false);
  };
  return (
    <section class="akv-scp ask-scp" data-part={pid()} aria-labelledby={`${id}-h`}>
      <h4 class="sr" id={`${id}-h`}>
        {question(props.part) || t("asks.approveRoutine")}
      </h4>
      {/* Solid 2's keyed <Show> re-keys only through a callback that takes the key (a zero-argument one does not type). */}
      <Show when={cardKey()} keyed>
        {(_key) => <ScriptCard routine={props.routine} programs={props.programs} places={places()} id={id} />}
      </Show>
      <div class="akb akv-scb" role="group" aria-label={t("asks.yourAnswer")}>
        <Refused why={why()} />
        {/* A comment goes with the answer (`answered` sends it as the answer's note), as on any other part. */}
        <NoteField ask={props.ask} part={props.part} />
        <div class="acts akb-acts">
          <button type="button" class="btn pri" disabled={busy() || going()} onClick={() => void submit("yes")}>
            {going() ? NOTE_UPLOADING() : t("asks.approveOn")}
          </button>
          <button type="button" class="btn" disabled={busy() || going()} onClick={() => void submit("no")}>
            {t("asks.w.decline")}
          </button>
          {/* Before the trail, so Dismiss stays the row's last button. */}
          <Show when={props.note}>
            <NoteToggle ask={props.ask} part={props.part} />
          </Show>
          {props.trail?.()}
        </div>
        <p class="q akv-scx">{t("asks.routineHow", { who: whoMid(props.asker) })}</p>
      </div>
    </section>
  );
}

export function AskCard(props: { id: string; inThread?: boolean; onClose?: () => void }): JSX.Element {
  const live = useRow("ask", () => props.id);
  // Dismissed from this device while on screen, the card stays where it is and repaints as dismissed (Needs you,
  // Dismiss an ask): the copy lets a withdrawn ask go at once (`predict.ts`), so the card holds the last row it drew
  // while the dismissal is on its way, shows the ask as dismissed once the hub has taken it, and reads its record to
  // show it as the hub keeps it. An ask that leaves any other way (answered, withdrawn elsewhere) leaves as before, and
  // nothing is read for it, unless this card's own Dismiss question is open: then it holds too (`holding`), and shows
  // how the ask ended.
  const [lastLive, setLastLive] = createSignal<Row | undefined>(undefined, { ownedWrite: true });
  const [ended, setEnded] = createSignal<Row | undefined>(undefined, { ownedWrite: true });
  // The card itself, and its block that says it was dismissed: the focus lands on them (never on another card's for
  // the same ask on the same screen).
  let articleEl: HTMLElement | undefined;
  let wdEl: HTMLElement | undefined;
  // Its ask left the copy while this card's own question was open (answered or withdrawn elsewhere meanwhile): the card
  // holds its last row while its record is read, then shows how it ended, so the question that closes has the card to
  // give the focus back to, never the composer.
  const [holding, setHolding] = createSignal(false, { ownedWrite: true });
  // It left the copy with an optional part of its own controls unanswered (a secret its answer unlocked, or one beside it): the
  // card holds its last row, only such parts still answerable (what is typed in them stays), while its record is read;
  // answered, with one still asked, it goes on from the record (`ended`). One with none leaves as it always did.
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  // Each row from the copy counts one: a read started for an earlier one, or after the card has gone, changes nothing.
  let reads = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stopReads = () => {
    reads++;
    if (timer) clearTimeout(timer);
    timer = undefined;
  };
  onCleanup(stopReads);
  createEffect(
    () => live(),
    (row) => {
      stopReads();
      if (row) {
        // Open again (its answer taken back): what was read of how it ended is no receipt of how it will.
        forgetAsk(str(row.id));
        setLastLive(() => row);
        if (untrack(ended)) setEnded(undefined);
        if (untrack(holding)) setHolding(false);
        if (untrack(late)) setLate(false);
        return;
      }
      const last = untrack(lastLive);
      if (!last) return;
      const askedHere = untrack(() => dismissOpenIn(articleEl));
      const mayBeLate = !dismissedHere(props.id) && mayAnswerLate(last);
      if (!dismissedHere(props.id) && !askedHere && !mayBeLate) {
        setLastLive(undefined);
        return;
      }
      if (askedHere) setHolding(true);
      if (mayBeLate) setLate(true);
      const mine = reads;
      const id = props.id;
      const again = (n: number) => {
        // Held for a part answered late: asked for as long as it takes (the line down), less and less often.
        if (n < 8 || mayBeLate) timer = setTimeout(() => read(n + 1), n < 8 ? 400 : 5_000);
      };
      const read = (n: number): void => {
        void fetchAsk(id, "fresh").then(
          (r) => {
            if (mine !== reads) return;
            // Withdrawn elsewhere, the card not asked about it here: it leaves, as it does with nothing left to answer.
            if (r && str(r.id) === id && str(r.state) === "withdrawn" && (askedHere || !mayBeLate)) setEnded(() => r);
            // Not taken yet, or not read: asked again a while.
            else if (r ? str(r.state) === "open" : n < 8 || !mayBeLate) again(n);
            // Answered meanwhile while its question was open here: shown as it ended, where it was.
            else if (r && untrack(holding) && str(r.id) === id) setEnded(() => r);
            // Answered with a part of its own still asked: it is answered here, late.
            else if (r && str(r.id) === id && hasLate(r)) setEnded(() => r);
            // It ended another way meanwhile (answered): it leaves, as an answered card does.
            else {
              setLastLive(undefined);
              setLate(false);
            }
          },
          () => mine === reads && again(n),
        );
      };
      read(0);
    },
  );
  // A part answered late here (`hasLate`): the copy does not hold the ask, so its record is read again to show it.
  createEffect(
    () => (ended() && late() ? props.id : ""),
    (id) => {
      if (!id) return;
      return onAnswerTaken(id, () => {
        void fetchAsk(id, "fresh").then(
          (r) => r && str(r.id) === id && props.id === id && untrack(ended) && setEnded(() => r),
          () => {},
        );
      });
    },
  );
  const ask = createMemo((): Row | null | undefined => {
    const l = live();
    if (l) return l;
    const e = ended();
    if (e && str(e.id) === props.id) return e;
    const k = lastLive();
    const h = dismissedHere(props.id);
    // Its own question open (`dismissOpenIn`, read here so the card never drops out for a beat before `holding` is set).
    // So is a part it may still take late (`mayAnswerLate`): what is typed in it would go with the card in that beat. The
    // card lets go of `lastLive` once the record says there is none.
    if (!k || str(k.id) !== props.id || (!h && !holding() && !mayAnswerLate(k) && !dismissOpenIn(articleEl))) return l;
    // Its question open here, or a part to answer late, its record not read yet: the card as it was.
    if (!h) return k;
    // Taken by the hub, its record not read yet: as the hub keeps it, from what was sent.
    if (h.done) return { ...k, state: "withdrawn", withdrawn: { by: { kind: "member", member: str(status()?.member) }, at: h.at, note: h.note, explicit: true, ...h.carried } };
    // On its way: the card as it was.
    return k;
  });
  /**
   * Dismissed from this card: once it repaints as dismissed, the keyboard on the block that says so. Only while the
   * keyboard is nowhere (the question just closed): never taken from where the member has since gone (the composer).
   */
  const focusDismissed = () => {
    const end = Date.now() + 5000;
    const look = () => {
      const at = document.activeElement;
      // The question closing still holds it for a moment, or gave it to the card while its block was not drawn yet
      // (`landing`); anywhere else, the member put it there.
      if (at && at !== document.body && at !== articleEl && !at.closest(".akd")) return;
      if (wdEl?.isConnected) return wdEl.focus({ preventScroll: true });
      if (Date.now() < end) requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  };
  /**
   * Where the focus lands when the question closes and what opened it has gone: this card's block that says it was
   * dismissed, else the card itself (answered or withdrawn elsewhere meanwhile, it stays where it was: `holding`). Made
   * focusable only then, and only until the focus leaves it, so a press on the card never takes the focus later.
   */
  const landing = (): HTMLElement | null => {
    if (wdEl?.isConnected) return wdEl;
    const el = articleEl;
    if (!el?.isConnected) return null;
    if (!el.hasAttribute("tabindex")) {
      el.tabIndex = -1;
      el.addEventListener("blur", () => el.removeAttribute("tabindex"), { once: true });
    }
    return el;
  };
  const thread = useRow("thread", () => str(ask()?.thread) || null);
  const role = useRow("role", () => str(thread()?.role) || null);
  const item = useRow("item", () => str(ask()?.item) || null);
  const all = createMemo(() => ((ask()?.parts as Row[] | undefined) ?? []));
  // The parts asked now (`when.ts`): by the answers given, as the hub decides; and, shown before it is sent, a
  // follow-up an option picked on the card opens.
  const asked = createMemo(() => activePartIds(all()));
  /**
   * Its answer left the copy and its record is not read yet: nothing the bar's kinds ask is answerable meanwhile. Not
   * under its own open question: the Dismiss that asked it is among those controls, and tells the card to hold.
   */
  const settlingNow = () => !live() && !ended() && !holding() && !dismissedHere(props.id) && !dismissOpenIn(articleEl);
  /**
   * Whether a part is answered on the card now: any of an open ask; on one answered already, only a part with controls
   * of its own the hub still asks (`lateOwnPart`).
   */
  const partLive = (p: Row) => {
    const a = ask();
    if (!a) return false;
    if (a.state === "open") return !settlingNow() || isOwnPart(p);
    return asksMember(a) && lateOwnPart(a, p, asked());
  };
  const staged = (part: string): Value | null => {
    const p = all().find((x) => str(x.id) === part);
    if (!p || p.answer) return null;
    const kind = str(spec(p).kind);
    // Files uploaded and not yet sent: a follow-up that waits on them shows as they go up, and goes as they are removed.
    if (kind === "file") {
      const h = heldOf(props.id, part);
      // Skipped: sends nothing, so a follow-up that waits on its files goes, as `stagedValue` has it.
      if (h.picked?.includes(SKIP)) return null;
      const files = h.open ? [] : (h.files ?? []).map((f) => f.id);
      return files.length ? { kind: "files", files } : null;
    }
    if (!["choice", "pick"].includes(kind)) return null;
    const picked = heldOf(props.id, part).picked ?? (str(p.recommended) ? [str(p.recommended)] : []);
    return picked.length ? { kind: "chosen", options: picked } : null;
  };
  const shown = createMemo(() => activePartIds(all(), staged));
  const parts = createMemo(() => all().filter((p) => shown().has(str(p.id))));
  const open1 = () => parts().filter((p) => !p.answer && asked().has(str(p.id)));
  const firstOpen = createMemo(() => open1()[0]?.id);
  // ---- A part with controls of its own whose answer closes the ask ----
  /** The other parts as drawn here, to bring one into view. */
  const partEls = new Map<string, HTMLElement>();
  const qOf = (p: Row): OwnQ => {
    const h = heldOf(props.id, str(p.id));
    return { part: p, ...stagedValue(p, h, cardNotes(props.id, ask() ?? undefined, p)), uploading: h.uploading ?? 0, noteUploading: h.noteUploading ?? 0 };
  };
  /**
   * Before a part with controls of its own sends (`EnsureActive`): closed, the ask takes nothing more typed in its other
   * questions, and the card goes with it. So where this answer closes it, those go first, as on the ask's own page
   * (`planOwn.ts`); where one is not finished, nothing goes, and it is brought into view.
   */
  const ensureActive = async (pid: string, value: Value): Promise<string | null> => {
    const a = ask();
    const id = props.id;
    const atOnce = () => ask()?.state !== "open" || parts().every((p) => !!p.answer || isOwnPart(p));
    if (!a || atOnce()) return null;
    let rows = all();
    const closes = (list: Row[]) => closesWith(list, new Map([[pid, value]]));
    const page = (): PlanPage<Row, OwnQ> => ({ asked: shown(), staged, qOf, sendable: (q) => sendable(a, q), touched: (q) => touched(id, q), own: isOwnPart });
    // As on the ask's page: said to stay open with something typed beside it, the hub's record is what says so, or not
    // read, the copy as it is by then. The part goes alone from a card whose ask stays open, whatever it waits on.
    if (!closes(rows) && leavesBehind(rows, pid, page(), value, true)) {
      const heard = await partsHeard(id, all);
      if (props.id !== id) return ANSWER_EARLIER();
      rows = heard ?? all();
      if (atOnce() || !rows.some((p) => str(p.id) === pid)) return null;
    }
    if (!closes(rows)) return null;
    const refuse = (why: string) => {
      hapticNotify("warning");
      return why;
    };
    if (dictatingIn(articleEl?.closest(CARD_SURFACE))) return refuse(t("asks.finishDictating"));
    const plan = planBefore(rows, pid, page(), value);
    if ("stuck" in plan) {
      const el = plan.stuck && partEls.get(str(plan.stuck.part.id));
      el?.scrollIntoView({ block: "nearest" });
      (el?.querySelector<HTMLElement>("input:checked") ?? el?.querySelector<HTMLElement>("textarea, input:not([type=file]), button"))?.focus({ preventScroll: true });
      return refuse(plan.stuck && goingUp(plan.stuck) ? t("asks.waitUploads") : ANSWER_EARLIER());
    }
    const why = await answerEach(id, plan.go);
    return why ? refuse(why) : null;
  };
  // One share to approve, its link's terms drawn from the hub: the context, the same terms in words, is left out (as on
  // the ask's page, `AskView.tsx`).
  const [termsTold, setTermsTold] = createSignal(true, { ownedWrite: true });
  const shareTold = createMemo(() => termsTold() && ask()?.state === "open" && parts().length === 1 && open1().length === 1 && drawsCardApproval(parts()[0]!));
  // ---- A bundle of proposed settings: long, or over several places, it is read on the ask's own page ----
  const bundled = useBundle(ask, parts, () => str(ask()?.project) || str(thread()?.project) || null);
  const previewed = createMemo(() => ((b) => (b && parts().length > (b.crossScope ? 3 : 4) ? b : null))(bundled.bundle()));
  /** Every change can be approved from here: none edited, commented on, answered otherwise, or rewritten since it was read. */
  const approvable = createMemo(() => {
    const a = ask();
    if (!a || !previewed() || a.state !== "open" || settlingNow()) return false;
    const r = answerOf(a);
    return r.ok && !r.own && r.parts.length === parts().length && approves(r.parts) && r.parts.every((p) => p.mine === null);
  });
  /** The part a spoken answer goes to: the first open one, when it asks for words. */
  const spokenPart = createMemo(() => {
    const p = open1()[0];
    return p && str(spec(p).kind) === "text" ? str(p.id) : null;
  });
  // What opens its source ends the last open part's row of answers; with no part open it has its own line.
  const lastOpen = createMemo(() => open1().at(-1)?.id);
  // How the asker changed it while it waited, newest first.
  const updates = createMemo(() => [...((ask()?.updates as Row[] | undefined) ?? [])].reverse());
  const big = createMemo(() => (ask() ? large(ask()!) : false));
  // Back to the thread the ask was raised in: never from inside that thread, nor for an ask no thread raised.
  const src = createMemo(() => (props.inThread ? null : sourceThread(ask(), thread())));
  // No thread raised it: its task, or the routine it holds, opens instead (Asks v2, slice 4).
  const openButton = () => (
    <Show when={src()} fallback={<OpenSource ask={ask()!} inThread={props.inThread} class="lk ask-src" />}>
      {(s) => <OpenThread thread={s().id} project={s().project} class="lk ask-src" />}
    </Show>
  );
  // Open and Dismiss end the last open part's row of answers, kept together so they wrap as one (`.ask-trail`, which each
  // kind of part places in its row: Dismiss alone too); with no part open to answer, they have their own line.
  // No thread to open: its task, or the routine it holds, opens instead, placed as Open thread would be.
  const origin = useSource(ask);
  const elsewhere = () => !src() && !!opensFrom(origin, props.inThread);
  // In a thread (T1, 7.2 rule 4): the card's buttons sit in one row, "Dismiss" last and quiet, which asks first in the
  // sheet of Dismiss ask (N1) and sends `ask.withdraw`. No More and no Answer in words there (the composer is below), but
  // Add a comment stays, before the trail, so Dismiss is still last (#17930).
  let dismissBtn: HTMLButtonElement | undefined;
  const canDismiss = () => !!props.inThread && dismissable(ask());
  const dismissButton = () => (
    <Show when={canDismiss()}>
      <button
        type="button"
        class="lk ask-dms"
        aria-label={t("asks.dismissThis")}
        ref={(el) => (dismissBtn = el)}
        onClick={() => {
          const a = ask();
          if (!a) return;
          openDismiss({
            ask: props.id,
            asker: askerName(thread(), role(), a),
            blocking: !!a.blocking,
            settled: isSettledAskThread(thread()),
            midTurn: inTurn(a, thread()),
            from: dismissBtn ?? null,
            landing,
            onDone: focusDismissed,
            about: dismissAbout(a, thread()),
          });
        }}
      >
        {t("asks.w.dismiss")}
      </button>
    </Show>
  );
  // N5: a script approval answers through N4's card, the same here as in Needs you, with its bar in the flow.
  const script = createMemo(() => (ask()?.state === "open" ? scriptApproval(ask()) : null), {
    equals: (a, b) => a === b || (!!a && !!b && str(a.part.id) === str(b.part.id) && JSON.stringify(a.routine) === JSON.stringify(b.routine)),
  });
  /** In a thread, short: several questions as a summary, the files by name, and a receipt once decided. */
  const shortCard = createMemo(() => !!props.inThread && hasFeature("asks_notices_ux_v2"));
  // ---- Several questions in a thread: where each stands, and one press for them all. Each is answered on the ask's page ----
  // Only questions whose answer says it all (an option, words, a model). With one that would do, spend, change or send
  // something the card is drawn as before, each part with its own buttons: never a yes in the summary's one press.
  const summed = createMemo(() => shortCard() && !bundled.bundle() && ask()?.state === "open" && parts().length > 1 && parts().every((p) => saysItAll(p)));
  const qState = (p: Row) => stateOf(props.id, p, cardNotes(props.id, ask() ?? undefined, p));
  const glance = createMemo((): Glance[] => {
    if (!summed()) return [];
    return parts().map((p, i): Glance => {
      const of = { part: str(p.id), n: i + 1, question: question(p) || str(ask()?.title) };
      if (p.answer) return { ...of, answer: decision(p).line, state: "answered" };
      return { ...of, ...glanceOf(props.id, qState(p)) };
    });
  }, { equals: sameContent });
  /** What one press would send: every question's answer, as the Inbox's tick does. None while one still needs the member. */
  const sendsAll = createMemo(() => {
    const a = ask();
    if (!a || !summed() || settlingNow()) return 0;
    const r = answerOf(a);
    return r.ok && !r.own ? r.parts.length : 0;
  });
  const trailPlace = () =>
    canDismiss() ? (lastOpen() ? "row" : "line") : trailAt({ open: ask()?.state === "open", lastOpen: !!lastOpen(), source: !!src() || elsewhere() });
  const trail = () => (
    <Show when={canDismiss()} fallback={openButton()}>
      <span class="ask-trail">
        {openButton()}
        {dismissButton()}
      </span>
    </Show>
  );
  return (
    <Show when={ask()} fallback={<Show when={shortCard() && live() === null}><AskReceipt id={props.id} decided={(p, action) => decision(p, action).line} failed={sendFailed} at={answeredAt} /></Show>}>
      {(a) => (
        <article ref={(el: HTMLElement) => (articleEl = el)} class={{ ask: true, lga: big(), ans: big() && a().state !== "open" }} aria-label={str(a().title)}>
          <h3>
            <Show when={props.onClose} fallback={<span>{str(a().title)}</span>}>
              <button type="button" class="ask-tg" aria-expanded="true" onClick={() => props.onClose?.()}>
                <span>{str(a().title)}</span>
              </button>
            </Show>
            <span class="ask-end">
              <Show when={a().state === "open"}>
                {/* A spoken answer is words: taken only by a part that asks for words, never by an approval (where words are
                    a no), a choice, a private value or a sign-in. */}
                <PlayAloud text={() => askSpoken(a())} label={t("asks.readAloud")} from={{ project: str(a().project) || undefined, thread: str(a().thread) || undefined }} onAnswer={spokenPart() ? (t) => answerSpoken(props.id, spokenPart()!, t) : undefined} />
              </Show>
              <Show when={updates().length > 0}>
                <span class="aupd-b">{t("asks.updated")}</span>
              </Show>
              <Kind ask={a()} />
              {/* The ask alone in the full column. Never in a thread's own window: an ask opened there has the window to itself
                  already, with its own Back to the thread. */}
              <Show when={!isPopoutWindow()}>
                <button type="button" class="ib ask-exp" aria-label={t("asks.expand")} title={t("asks.expand")} onClick={() => openAskExpanded(props.id)}>
                  <Ic i="i-full" class="ic s" />
                </button>
              </Show>
              {/* Its ID, open or closed: to name it in a message, where it becomes a chip. */}
              <CopyIdButton id={props.id} kind="ask" class="ib ask-copy" small />
              {/* More, after who asked: Dismiss ask alone (the thread's own header has Snooze). In a thread the card has
                  no More: its Dismiss is the last button of its row. */}
              <Show when={!props.inThread}>
                <AskMoreMenu ask={a()} thread={thread()} role={role()} label={t("asks.moreWhat", { title: str(a().title) })} onDone={focusDismissed} landing={landing} />
              </Show>
              <Show when={props.onClose}>
                <button type="button" class="ib ask-min" aria-label={t("asks.minimise")} title={t("asks.minimise")} onClick={() => props.onClose?.()}>
                  <Ic i="i-chev" class="ic s" />
                </button>
              </Show>
            </span>
          </h3>
          <Show when={categoryOf(a())}>
            {(c) => <p class="ntc-r"><span class="ntc">{c()}</span></p>}
          </Show>
          {/* Where it comes from and what it is about, before what it asks: the member reads it cold. */}
          <AskOrigin ask={a()} thread={thread()} role={role()} item={item()} inThread={props.inThread} class="q wh" tag={<ProjectTag project={str(a().project) || str(thread()?.project) || null} />} />
          <Lead text={shareTold() ? "" : contextOf(a())} id={`lead-${props.id}`} />
          <Show when={updates().length > 0}>
            <details class="aupd">
              <summary>{t("asks.showChanges")}</summary>
              <ol>
                <For each={updates()}>
                  {(u) => (
                    <li>
                      <p class="aupd-r">{str(u.reason)}</p>
                      <Show when={Array.isArray(u.summary) && (u.summary as unknown[]).length > 0}>
                        <ul>
                          <For each={(u.summary as unknown[]).map(str)}>{(line) => <li>{line}</li>}</For>
                        </ul>
                      </Show>
                      <span class="q num">{((x) => x.charAt(0).toUpperCase() + x.slice(1))(agoSaid(ago(Number(u.at))))}</span>
                    </li>
                  )}
                </For>
              </ol>
            </details>
          </Show>
          <Show when={(!a().record_raised || (Array.isArray(a().blocks) && (a().blocks as unknown[]).length > 0)) && blocksSummary(blocksOf(a()))}>
            {(shows) => (
              <button type="button" class="rbk-sum" aria-label={t("asks.readAll", { what: shows() })} onClick={() => openAsk(props.id)}>
                <Ic i="i-img" class="ic s" />
                <span class="one">{shows()}</span>
              </button>
            )}
          </Show>
          {/* What it brings, in place: pictures small, the rest by name, each opening full size (B66). Their notes go
              with the first open part's answer; answered, they are only shown. */}
          <Show when={a().state !== "withdrawn" && ((a().attachments as Row[] | undefined) ?? []).length > 0}>
            <AttachedStrip
              ask={props.id}
              items={(a().attachments as Row[] | undefined) ?? []}
              thread={str(a().thread) || null}
              to={a().state === "open" && firstOpen() ? { kind: "ask", ask: props.id, part: str(firstOpen()) } : null}
              onMore={() => openAsk(props.id)}
            />
          </Show>
          {/* What it is asked about, by name: pressed, the ask expanded, the file beside its questions. */}
          <Show when={shortCard() && a().state !== "withdrawn"}>
            <AskFiles ask={props.id} count={Number(a().pinned_deliverables_count ?? 0) || undefined} rev={a().pins_rev} />
          </Show>
          <Show
            when={a().state !== "withdrawn"}
            fallback={
              <>
                {/* Dismissed by a member, the block says it, and who. */}
                <Show when={!isDismissal(a().withdrawn as Row | undefined)}>
                  <p class="q">{stateWord(a())}</p>
                </Show>
                <Dismissed ask={a()} id={`ask-${props.id}-wd`} ref={(el) => (wdEl = el)} />
              </>
            }
          >
            <Show when={previewed()}>
              {(b) => (
                <div class="pt">
                  <BundlePreview bundle={b()} ask={{ state: str(a().state), together: !!a().together }} labelOf={bundled.labelOf} />
                  <Show when={a().state === "open"}>
                    <div class="acts">
                      <button type="button" class="btn pri" onClick={() => openAsk(props.id)}>
                        {t("asks.review")}
                      </button>
                      <Show when={approvable()}>
                        <button type="button" class="btn" data-hold="" disabled={answeringRows().has(props.id)} onClick={() => void answerRows([a()])}>
                          {t("inbox.queue.approveAll", { n: b().changes })}
                        </button>
                      </Show>
                      {trailPlace() === "row" ? trail() : null}
                    </div>
                  </Show>
                </div>
              )}
            </Show>
            <Show when={summed()}>
              <div class="pt agl-pt">
                <For each={parts()} keyed={(p) => str(p.id)}>
                  {(p) => <LineWatch ask={props.id} part={p()} />}
                </For>
                <AnswerGlance rows={glance()} onJump={() => openAskExpanded(props.id)} />
                <div class="acts">
                  <Show when={sendsAll() > 0}>
                    <button type="button" class="btn pri" data-hold="" disabled={answeringRows().has(props.id)} onClick={() => void answerRows([a()])}>
                      {sendLabel(sendsAll(), allAskers(props.id, parts().filter((p) => !p.answer).map(qState)))}
                    </button>
                  </Show>
                  <button type="button" class={sendsAll() > 0 ? "btn" : "btn pri"} onClick={() => openAskExpanded(props.id)}>
                    {t("asks.review")}
                  </button>
                  {trailPlace() === "row" ? trail() : null}
                </div>
              </div>
            </Show>
            <For each={previewed() || summed() ? [] : parts()} keyed={(p) => str(p.id)}>
              {(p) => (
                <Show
                  when={!(script() && str(script()!.part.id) === str(p().id))}
                  fallback={
                    <ScriptPart
                      ask={props.id}
                      part={p()}
                      routine={script()!.routine as Row}
                      programs={script()!.programs}
                      project={str(a().project) || str(thread()?.project) || null}
                      asker={askerName(thread(), role())}
                      note={wordsTaken(a(), p())}
                      trail={trailPlace() === "row" && str(p().id) === lastOpen() ? trail : undefined}
                    />
                  }
                >
                <Part
                  ask={props.id}
                  askRow={a()}
                  title={str(a().title)}
                  part={p()}
                  first={str(p().id) === firstOpen()}
                  big={big()}
                  live={partLive(p())}
                  pending={!asked().has(str(p().id))}
                  always={canAlways(a(), p())}
                  words={props.inThread ? false : wordsTaken(a(), p())}
                  note={wordsTaken(a(), p())}
                  trail={trailPlace() === "row" && str(p().id) === lastOpen() ? trail : undefined}
                  watch={() => a().rev}
                  thread={str(a().thread) || null}
                  native={!!a().record_raised}
                  placing={bundled.grouped() ? "always" : undefined}
                  onTerms={setTermsTold}
                  ensureActive={(value) => ensureActive(str(p().id), value)}
                  onEl={(el) => partEls.set(str(p().id), el)}
                />
                </Show>
              )}
            </For>
          </Show>
          <Show when={trailPlace() === "line"}>
            <p class="dsc">{trail()}</p>
          </Show>
          <Show when={big() && a().state === "open" && !previewed() && !summed()}>
            <span class="rdl">
              <button type="button" class="lk" onClick={() => openAsk(props.id)}>
                {t("asks.readItAll")}
              </button>
              <span class="q num">{t("asks.minRead", { n: readTime(a()) })}</span>
            </span>
          </Show>
        </article>
      )}
    </Show>
  );
}
