// The open ask's questions and its answer bar (Asks v2, slice 4; owner, 9 Dec 2026: "One page, every question on it",
// "A field under every question"). Every question asked now sits on the ledger's two axes, numbered when there are
// several, all on one scrolling page, 36px apart: its heading, what it rests on, its options (the agent's recommendation
// tagged and picked), Answer in words, and Skip this one on a question that need not be answered; under them one field,
// "Add a comment" beside a picked option or "Your answer" under Answer in words, none when skipped. A follow-up arrives
// under the answer that calls for it. The bar is docked at the ask's foot with one filled button named for what it
// sends: one question has its next line, its field and its verdicts; several read every answer back by number, each a
// way back to its question, and the button counts them. Send with an answer missing sends nothing: it brings the
// question into view, puts the focus there and says what is missing where it is fixed.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, flush, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Diff } from "../md/Code";
import { Words } from "../md/Words";
import { Ic, cap, str } from "../ui";
import { useRow } from "../sync";
import { lessMotion } from "../appearance/motion";
import { VoiceButton } from "../dictation/VoiceButton";
import { insertAt } from "../dictation/record";
import { VoiceBar, VoiceNotice, useVoiceHost } from "../dictation/voiceHost";
import { AlwaysScope, ChangeFields, FullWords, PartControls, Refused, Rewritten, alwaysId, asFields, groupName, options, question, trackRewrite, wordsTaken } from "./AskCard";
import type { BeforeSend, EnsureActive } from "./AskCard";
import { AskNoteChips } from "./AskNotes";
import { DraftEditor } from "./Draft";
import { heldOf, hold } from "./held";
import type { HeldFile } from "./held";
import { FileUpload } from "./FileUpload";
import { filesLabel } from "./fileWords";
import { takesNote } from "./lead";
import { NoteChips, NoteClip, noteZone } from "./NoteAttach";
import { carriesNote } from "./noteWords";
import { changeQuestion, nativeStructured, primaryLabel } from "./native";
import { Options } from "./Options";
import { PageReview } from "./PageReview";
import { NOTES_NEXT, VERDICT_KINDS, sendNotesLabel } from "./askReviewNotes";
import { choicesOf } from "./quick";
import type { Choice } from "./quick";
import { ReviewBlocks } from "./ReviewBlocks";
import { commentFold, commentHeld } from "./commentFold";
import { shouldPromptForChanges, type RequestComposerProps } from "./requestChanges";
import { HOLD, clickStart } from "./focusQueue";
import type { CommentFold } from "./commentFold";
import { createProjectLabel, editedByMember, initialOf, isProjectSetup, modelAnswerWords } from "./askEdits";
import { ModelChoice } from "./ModelPart";
import { ProposalEditor, ProposalText, blocksBeside, editorShown, editsInPlace } from "./ProposalEditor";
import { OWN } from "./ownParts";
import { ProposalActions, ProposalCard } from "./ProposalCard";
import { cardKind } from "./proposalFacts";
import { minorWords } from "./currency";
import { SPEND_PART_HEADING, SpendApprovalPart, isLinkSpendPart } from "./SpendApprovalPart";
import { VaultUnlockPart } from "./VaultUnlockPart";
import { readVaultUnlock, unlockHeading } from "./vaultUnlock";
import { OutwardDraftPart } from "./OutwardDraftPart";
import { PreflightApprovalPart } from "./PreflightApprovalPart";
import { SecretLeasePart } from "./SecretLeasePart";
import { draftHeading, readOutwardDraft } from "./outwardDraft";
import { readPreflight } from "./preflightApproval";
import { leaseHeading, readSecretLease } from "./secretLease";
import { SpendCardBadge, vaultLabel } from "../settings/vaultParts";
import { SKIP, WORDS, fileSendLabel, pickedOf, stagedValue } from "./rowAnswer";
import type { Value } from "./when";

const spec = (p: Row) => (p.spec ?? {}) as Row;
const kindOf = (p: Row) => str(spec(p).kind);

/** The kinds a yes or a no answers: their verdicts are the bar's buttons on a one-question ask, rows on several. */
export const VERDICTS = VERDICT_KINDS;

/** A spend's amount, kept in minor units, in its currency: `$12.50`. */
export const spendAmount = (amount: unknown, currency: string): string => (typeof amount === "number" ? minorWords(amount, currency) : "");

/** A question's heading: what it asks, or for a part that shows something to judge, what that is. */
export function headingOf(p: Row): string {
  const q = question(p).trim();
  if (q) return q;
  const s = spec(p);
  switch (kindOf(p)) {
    case "draft":
      return `Send this to ${str(s.recipient) || "them"}?`;
    case "page":
      return "Is this deliverable right?";
    case "sign_off":
      return "Sign this off?";
    case "spend":
      return isLinkSpendPart(p) ? SPEND_PART_HEADING : "Approve this spend?";
    case "change":
      return isProjectSetup(p) ? "Create this project?" : (changeQuestion(p) ?? "Make this change?");
    case "connect":
      // A profile a check found signed out: Sign in again; from before the integrations, the account it names.
      return str(s.integration_profile) || !str(s.account) ? "Sign in again" : `Sign in to ${str(s.account)}`;
    case "private":
      return "Give the value asked for";
    case "secret":
      return str(s.what) || `Add the secret ${str(s.name)}`;
    case "computer_use":
      return "Set up computer use";
    case "outward_draft":
      return draftHeading(readOutwardDraft(s).channel);
    case "preflight_approval": {
      const a = readPreflight(s).action;
      return a ? `${a}?` : "Approve this action?";
    }
    case "secret_lease":
      return leaseHeading(readSecretLease(s));
    case "vault_unlock": {
      const x = readVaultUnlock(s);
      return unlockHeading({ secret: x.secret, label: vaultLabel(x.secret) || x.label });
    }
    default:
      return "Your answer";
  }
}

/**
 * What a yes and a no read as for a part that acts, as its buttons name them. With notes of the member's waiting
 * (`notes`, `askReviewNotes.ts`), the no sends them back: "Send notes", "Send notes (3)".
 */
export function verdictLabels(p: Row, notes = 0, ask?: string): { yes: string; no: string } {
  const l = verdictWords(p, ask);
  return notes > 0 ? { yes: l.yes, no: sendNotesLabel(notes) } : l;
}

function verdictWords(p: Row, ask?: string): { yes: string; no: string } {
  const k = kindOf(p);
  if (k === "approve") return { yes: primaryLabel(p, "Approve"), no: "Decline" };
  // A proposed project says whether the member edited it: "Create project (edited)".
  if (k === "change" && isProjectSetup(p)) return { yes: createProjectLabel(editedByMember(p, ask ? heldOf(ask, str(p.id)).edit : undefined)), no: "Not now" };
  if (k === "change") return { yes: primaryLabel(p, "Make it"), no: "Not now" };
  if (k === "sign_off") return { yes: "Sign off", no: "Not now" };
  if (k === "draft") return { yes: "Send", no: "Not now" };
  if (k === "page") return { yes: "Approve", no: "Request changes" };
  return { yes: "Approve", no: "Not now" };
}

/**
 * One question's state as the bar reads it: its value, whether it was skipped, whether it is written in words; for a
 * `file` part, the files uploaded for it and how many are still on their way; the member's notes that go with its
 * answer (`notes`), and whether, with nothing picked by the member, it sends them back (`sendsNotes`).
 */
export type QState = { part: Row; value: Value | null; skipped: boolean; words: boolean; files: HeldFile[]; uploading: number; noteUploading: number; notes: number; sendsNotes: boolean };

export function stateOf(ask: string, part: Row, notes = 0): QState {
  const h = heldOf(ask, part.id as string);
  const st = stagedValue(part, h, notes);
  return { part, ...st, files: h.files ?? [], uploading: h.uploading ?? 0, noteUploading: h.noteUploading ?? 0, notes };
}

/** What Send found missing on a question: an option to pick, its words, or a file to upload. */
export type Missing = "pick" | "words" | "file";

/** What is missing from a question asked and required: nothing, a pick, its words, or a file. */
export function missingOf(q: QState): Missing | null {
  if (q.value || q.skipped || q.part.required === false) return null;
  const k = kindOf(q.part);
  if (OWN.has(k)) return null;
  if (k === "file" && !q.words) return "file";
  return q.words || k === "text" ? "words" : "pick";
}

/** How one answer reads back in the bar: the option, the verdict, the words, Skipped, or No answer yet. */
export function readBack(q: QState): string {
  if (q.skipped) return "Skipped";
  if (q.sendsNotes) return sendNotesLabel(q.notes);
  const v = q.value;
  if (!v) return "No answer yet";
  // On one line: a draft's paragraphs read as one run of words.
  if (v.kind === "text") return str(v.text).replace(/\s+/g, " ").trim();
  if (v.kind === "model") return modelAnswerWords(v as Row);
  if (v.kind === "files") return filesLabel(q.files.map((f) => f.name), ((v.files as unknown[] | undefined) ?? []).length);
  if (v.kind === "chosen") {
    const cs = choicesOf(q.part);
    return ((v.options as string[] | undefined) ?? []).map((id) => cs.find((c) => c.id === id)?.label ?? id).join(", ");
  }
  const l = verdictLabels(q.part, q.notes);
  return v.kind === "no" ? l.no : l.yes;
}

/**
 * A field that grows with its words: a comment beside an answer, or the answer in the member's words. Either carries
 * files and references (Attach, a paste or a drop), chips under it, sent with the answer as the comment's.
 */
function Field(props: {
  ask: string;
  part: string;
  words: boolean;
  id: string;
  class?: string;
  fallback?: string;
  /** Its chips drawn elsewhere (the answer bar's, across the whole bar): what to say, and the field, handed out. */
  chips?: { said: (words: string) => void; area: (el: HTMLTextAreaElement) => void };
  /** The answer bar's comment, folded to its icon where the bar is narrow (`commentFold.ts`). */
  fold?: CommentFold;
  /** Its words instead of Add a comment while it asks for something (Request changes' What changes?). */
  prompt?: string;
  /** A key in the field, before its own Escape (the fold's): what the bar does with it, `preventDefault` to take it. */
  onKey?: (e: KeyboardEvent) => void;
}): JSX.Element {
  const h = () => heldOf(props.ask, props.part);
  const label = () => (props.words ? "Your answer" : (props.prompt ?? "Add a comment"));
  let area: HTMLTextAreaElement | undefined;
  const [own, setOwn] = createSignal("", { ownedWrite: true });
  const said = () => own();
  const setSaid = (words: string) => (props.chips ? props.chips.said(words) : setOwn(words));
  const zone = noteZone({ ask: () => props.ask, part: () => props.part, said: setSaid });
  const askRow = useRow("ask", () => props.ask);
  // Spoken, the bar takes the field's row over: the field stays, hidden, with what was typed.
  const voice = useVoiceHost();
  // While its mic records or writes down, the comment never folds away under it.
  props.fold?.recording(() => voice.on());
  onCleanup(() => props.fold?.recording(undefined));
  // Kept as typed; emptied (and nothing else written for the part), what is left is no longer spoken.
  const typed = (v: string) => {
    const other = props.words ? h().note : h().words;
    const spoken = v.trim() || other?.trim() ? {} : { dictated: undefined };
    hold(props.ask, props.part, props.words ? { words: v, why: "", ...spoken } : { note: v, ...spoken });
  };
  return (
    <div
      class={`akf-w${props.class ? ` ${props.class}` : ""}`}
      data-drag={zone.over() ? "" : undefined}
      onDragEnter={zone.onDragEnter}
      onDragOver={zone.onDragOver}
      onDragLeave={zone.onDragLeave}
      onDrop={zone.onDrop}
      onPaste={zone.onPaste}
      onFocusIn={() => props.fold?.focused()}
    >
      <div class={{ "akf-r": true, "vcb-rec": voice.on() }} data-voice-phase={voice.on() ? voice.phase() : undefined}>
        <label class="akf">
          <span class="sr">{label()}</span>
          <textarea
            id={props.id}
            ref={(el) => {
              area = el;
              props.chips?.area(el);
              props.fold?.area(el);
            }}
            rows={1}
            placeholder={label()}
            value={props.words ? (h().words ?? props.fallback ?? "") : str(h().note)}
            onInput={(e) => (typed(e.currentTarget.value), voice.clearNotice())}
            onKeyDown={(e) => {
              if (voice.on()) return;
              props.onKey?.(e);
              props.fold?.escape(e);
            }}
          />
        </label>
        <NoteClip ask={props.ask} part={props.part} said={setSaid} />
        <VoiceButton
          id={voice.mic}
          quiet
          onText={(w) => area && (insertAt(area, w), hold(props.ask, props.part, { dictated: true }), area.focus())}
          thread={str(askRow()?.thread) || undefined}
          project={str(askRow()?.project) || undefined}
          scoped
        />
        <VoiceBar host={voice} field={() => area} />
      </div>
      <VoiceNotice host={voice} />
      <Show when={!props.chips}>
        <NoteChips ask={props.ask} part={props.part} said={said()} back={() => area} />
      </Show>
    </div>
  );
}

/**
 * A comment and nothing more (a script approval's bar): typed or spoken, kept beside the part (`held.ts`) and sent with
 * its answer, signed as dictated when the mic put words in. No Attach: what it approves carries no files.
 */
export function CommentField(props: { ask: string; part: string; label: string; class?: string; id?: string; fold?: CommentFold }): JSX.Element {
  let area: HTMLTextAreaElement | undefined;
  const askRow = useRow("ask", () => props.ask);
  const voice = useVoiceHost();
  props.fold?.recording(() => voice.on());
  onCleanup(() => props.fold?.recording(undefined));
  return (
    <div class={`akf-w${props.class ? ` ${props.class}` : ""}`} onFocusIn={() => props.fold?.focused()}>
      <div class={{ "akf-r": true, "vcb-rec": voice.on() }} data-voice-phase={voice.on() ? voice.phase() : undefined}>
        <label class="akf">
          <span class="sr">{props.label}</span>
          <textarea
            id={props.id}
            ref={(el) => ((area = el), props.fold?.area(el))}
            onKeyDown={(e) => !voice.on() && props.fold?.escape(e)}
            rows={1}
            placeholder={props.label}
            value={str(heldOf(props.ask, props.part).note)}
            onInput={(e) => (hold(props.ask, props.part, e.currentTarget.value.trim() ? { note: e.currentTarget.value } : { note: e.currentTarget.value, dictated: undefined }), voice.clearNotice())}
          />
        </label>
        <VoiceButton
          id={voice.mic}
          quiet
          onText={(w) => area && (insertAt(area, w), hold(props.ask, props.part, { dictated: true }), area.focus())}
          thread={str(askRow()?.thread) || undefined}
          project={str(askRow()?.project) || undefined}
          scoped
        />
        <VoiceBar host={voice} field={() => area} />
      </div>
      <VoiceNotice host={voice} />
    </div>
  );
}

/**
 * The comment folded to its icon, at the head of the answer bar's buttons (`commentFold.ts`): drawn only where the bar is
 * too narrow for the field beside them (`asks-focus.css`), and only while the comment holds nothing. Opened, it stays
 * as the toggle that folds the empty field back.
 */
export function CommentIcon(props: { fold: CommentFold; field: string }): JSX.Element {
  return (
    <Show when={props.fold.toggles()}>
      <button
        type="button"
        class="akb-cm"
        ref={(el) => props.fold.button(el)}
        aria-label="Add a comment"
        title="Add a comment"
        aria-expanded={props.fold.open() ? "true" : "false"}
        aria-controls={props.field}
        onClick={() => props.fold.toggle()}
      >
        <Ic i="i-note" class="ic s" />
      </button>
    </Show>
  );
}

/** What a part rests on, before what it asks: an approval's Does, Where and Undo, a change, a sign-off, a spend. */
export function PartLead(props: { ask: Row; part: Row; id: string; disabled?: boolean; live?: boolean; words?: boolean }): JSX.Element {
  /** Its proposal drawn as fields: only where it is answered (`live`), never on a part read as it stands. */
  const editing = () => props.live !== false && editorShown(str(props.ask.id), props.part);
  const s = () => spec(props.part);
  const k = () => kindOf(props.part);
  const kv = (rows: Array<[string, unknown]>) => rows.filter(([, v]) => str(v));
  const native = () => nativeStructured(props.ask, props.part);
  /** A proposed rule or role: its own card says all of it, read or edited. */
  const card = () => cardKind(props.ask, props.part) !== null;
  return (
    <>
      <Switch>
        <Match when={card()}>
          <ProposalCard ask={str(props.ask.id)} row={props.ask} part={props.part} id={`${props.id}-pe`} thread={str(props.ask.thread) || null} live={props.live !== false} disabled={props.disabled} />
        </Match>
        <Match when={k() === "approve" && !native()}>
          <Show when={kv([["Does", s().does], ["Where", s().where], ["Undo", s().undo]]).length}>
            <dl class="kv akv-kv">
              <For each={kv([["Does", s().does], ["Where", s().where], ["Undo", s().undo]])}>
                {([t, v]) => (
                  <div>
                    <dt>{t}</dt>
                    <dd>
                      <Words text={str(v)} id={`${props.id}-ap-${t}`} class="akm" />
                    </dd>
                  </div>
                )}
              </For>
            </dl>
          </Show>
        </Match>
        {/* A proposal the member may change before confirming: its fields, edited in place. */}
        <Match when={editing()}>
          <ProposalEditor ask={str(props.ask.id)} part={props.part} id={`${props.id}-pe`} disabled={props.disabled} />
        </Match>
        <Match when={k() === "change" && !native()}>
          <Show when={asFields(props.part)} fallback={<Diff name="change.txt" before={str(s().before)} after={str(s().after)} label="Now and after" />}>
            <ChangeFields part={props.part} id={`${props.id}-cf`} />
          </Show>
        </Match>
        <Match when={k() === "sign_off"}>
          <Show when={str(s().what)}>
            <Words text={str(s().what)} id={`${props.id}-w`} class="rp-p akm" />
          </Show>
          <Show when={((s().proofs as Row[] | undefined) ?? []).length}>
            <section class="rs" aria-labelledby={`${props.id}-pr`}>
              <h3 id={`${props.id}-pr`}>Proofs</h3>
              <ul class="lge lge-proofs">
                <For each={(s().proofs as Row[]) ?? []}>
                  {(pr) => (
                    <li>
                      <Ic i="i-pass" class="ic s" />
                      <span class="ln">{str(pr.what)}</span>
                      <span class="q num">{str(pr.version)}</span>
                    </li>
                  )}
                </For>
              </ul>
            </section>
          </Show>
        </Match>
        {/* A spend approved in Link: its own ledger (Link's request, account, card and status), read only here. */}
        <Match when={k() === "spend" && isLinkSpendPart(props.part)}>
          <SpendApprovalPart ask={props.ask} part={props.part} heading={false} live={false} />
        </Match>
        {/* An outward draft, a pre-flight approval and a secret lease, read only here: each is answered by its own part. */}
        <Match when={k() === "outward_draft"}>
          <OutwardDraftPart ask={props.ask} part={props.part} heading={false} live={false} />
        </Match>
        <Match when={k() === "preflight_approval"}>
          <PreflightApprovalPart ask={props.ask} part={props.part} heading={false} live={false} />
        </Match>
        <Match when={k() === "secret_lease"}>
          <SecretLeasePart ask={props.ask} part={props.part} heading={false} live={false} />
        </Match>
        <Match when={k() === "vault_unlock"}>
          <VaultUnlockPart ask={props.ask} part={props.part} live={false} />
        </Match>
        <Match when={k() === "spend"}>
          <dl class="kv akv-kv">
            <For each={kv([["Vendor", s().vendor], ["For", s().item], ["Amount", spendAmount(s().amount, str(s().currency))], ["How often", cap(str(s().how_often).replace(/_/g, " "))]])}>
              {([t, v]) => (
                <div>
                  <dt>{t}</dt>
                  <dd class="num">{str(v)}</dd>
                </div>
              )}
            </For>
            {/* The vault card it would pay with (VC-3): its brand, last four and label, never more. */}
            <Show when={str(s().card)}>
              <div class="vt-spend-r">
                <dt>Card</dt>
                <dd>
                  <SpendCardBadge name={str(s().card)} />
                </dd>
              </div>
            </Show>
          </dl>
        </Match>
        <Match when={k() === "private" && str(s().what)}>
          <Words text={str(s().what)} id={`${props.id}-pv`} class="rp-p akm" />
        </Match>
      </Switch>
      {/* The record's own asks: their blocks stand for the words, which are whole a tap away. A caller that draws the
          blocks after this (`words={false}`) puts the words under them itself. */}
      <Show when={props.words !== false && native() && !editing() && !card()}>
        <FullWords part={props.part} />
      </Show>

    </>
  );
}

/** What is decided by reading a few words and pressing: its question, facts and options stand on a surface of their own. */
const CARDED = new Set(["choice", "pick", "approve", "sign_off", "spend", "text", "model"]);
/** Whether a part's question is drawn on that surface: never one that shows something with surfaces of its own (blocks). */
export const carded = (part: Row): boolean => CARDED.has(str((part.spec as Row | undefined)?.kind)) && !(Array.isArray(part.blocks) && part.blocks.length > 0);

/** One question of the open ask, to answer. */
export function Question(props: {
  ask: Row;
  part: Row;
  /** Its number when the ask has several questions; null for the only one. */
  n: number | null;
  id: string;
  thread: string | null;
  watch: () => unknown;
  /** What Send found missing here, said where it is fixed until it is given. */
  fault: Missing | null;
  /** Brought in by an answer just picked: it arrives under it. */
  fresh: boolean;
  /** Asked before a part answered by its own controls (a private value, a sign-in) sends: the ask's hold. */
  beforeSend?: BeforeSend;
  /** For such a part: the parts it waits on, answered first where they are not yet. */
  ensureActive?: EnsureActive;
  /** Held back while the ask's answer is on its way. */
  disabled?: boolean;
  /** The member's notes that go with its answer (`askReviewNotes.ts`): a no sends them back. */
  notes?: number;
  /** The question the Review queue's 1 to 9 pick on (`reviewQueue.ts`): marked for them and for their keys. */
  rqOptTarget?: boolean;
}): JSX.Element {
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const k = () => kindOf(props.part);
  const single = () => props.n === null;
  const s = () => spec(props.part);
  const h = () => heldOf(askId(), pid());
  /** The notes that go with its answer, as a value: a page read again that counts the same never redraws its rows. */
  const notes = createMemo(() => props.notes ?? 0);
  trackRewrite(askId, () => props.part);
  const several = () => (k() === "choice" ? !!s().several : k() === "pick" ? s().at_most !== 1 : false);
  const words = () => wordsTaken(props.ask, props.part);
  /** The rows to pick from: the options (or, on several questions, a yes and a no), Answer in words, Skip this one. */
  const rows = createMemo((): Choice[] => {
    const kind = k();
    const verdicts = (): Choice[] => {
      const n = notes();
      // With notes waiting, the no sends them back, and says so.
      if (kind !== "page") return choicesOf(props.part).map((c) => (c.id === "no" && n > 0 ? { ...c, label: sendNotesLabel(n) } : c));
      const l = verdictLabels(props.part, n);
      return [
        { id: "yes", label: l.yes, consequence: "", value: { kind: "yes" } },
        { id: "no", label: l.no, consequence: "", value: { kind: "no" } },
      ];
    };
    const base = kind === "choice" || kind === "pick" ? choicesOf(props.part) : VERDICTS.has(kind) && !single() ? verdicts() : [];
    if (!base.length) return [];
    const extra: Choice[] = [];
    if (words()) extra.push({ id: WORDS, label: "Answer in words", consequence: "", value: { kind: "text" } });
    if (props.part.required === false) extra.push({ id: SKIP, label: "Skip this one", consequence: "", value: { kind: "skip" } });
    return [...base, ...extra];
  });
  const picked = () => pickedOf(props.part, h(), notes());
  const pick = (ids: string[]) => {
    const was = picked();
    const special = [WORDS, SKIP].find((x) => ids.includes(x) && !was.includes(x));
    const next = special ? [special] : ids.length > 1 ? ids.filter((x) => x !== WORDS && x !== SKIP) : ids;
    hold(askId(), pid(), { picked: next, why: "", open: next.includes(WORDS) });
  };
  const st = () => stagedValue(props.part, h(), notes());
  /** The field under the question: the answer in words, or a comment beside a pick; none when skipped. */
  const field = (): "words" | "note" | null => {
    if (single()) return null;
    if (st().skipped) return null;
    // A private value, a secret or a sign-in draws its own field: never one that takes files or references (the hub
    // refuses them there), even with words held open.
    if (OWN.has(k())) return null;
    // A text part that starts filled: its proposal is the field (`ProposalText`), never a second one.
    // Gated on Answer in words being opened, never on words held: typing into the proposal holds words, and must
    // never take the field it is typed in away.
    if (k() === "text" && initialOf(props.part) && !h().open) return null;
    if (k() === "text" || st().words) return "words";
    // A model picked (or suggested): a comment goes beside it.
    if (k() === "model") return st().value || carriesNote(h()) ? "note" : null;
    // A comment goes beside a pick, beside files once one is up, beside notes sent back, or when carrying files/references.
    return (picked().length || st().sendsNotes || (k() === "file" && st().value) || carriesNote(h())) && takesNote(k()) ? "note" : null;
  };
  const hid = () => `${props.id}-h`;
  /** A proposed rule or role: the question is its card's head, and Edit stands at the end of its line. */
  const card = createMemo(() => cardKind(props.ask, props.part) !== null);
  return (
    <section class={{ "akv-pt": true, akq: true, "akq-new": props.fresh, "akq-card": carded(props.part) }} data-part={pid()} data-rq-opt-target={props.rqOptTarget ? "" : undefined} aria-labelledby={hid()}>
      <h2 class="akq-h" id={hid()} tabindex="-1">
        <Show when={props.n !== null}>
          <span class="n num">{props.n}</span>
        </Show>
        <span class="akv-q">{headingOf(props.part)}</span>
      </h2>
      <Show when={card()}>
        <ProposalActions class="akq-act" ask={askId()} part={props.part} id={`${props.id}-pe`} disabled={props.disabled} />
      </Show>
      <div class="akq-b">
        <Rewritten ask={askId()} part={props.part} />
        <PartLead ask={props.ask} part={props.part} id={props.id} disabled={props.disabled} words={false} />
        <Show when={!card() && blocksBeside(askId(), props.part)}>
          <ReviewBlocks blocks={props.part.blocks} ask={askId()} part={pid()} thread={props.thread} id={`${props.id}-bk`} live watch={props.watch} />
        </Show>
        {/* Its whole words under what its blocks show, as the Inbox card has them (AskCard). */}
        <Show when={!card() && nativeStructured(props.ask, props.part) && !editorShown(askId(), props.part)}>
          <FullWords part={props.part} />
        </Show>
        {/* A proposal read as the record drew it: Edit, under what it shows, opens its fields in place. */}
        <Show when={!card() && editsInPlace(props.part) && !editorShown(askId(), props.part)}>
          <ProposalEditor ask={askId()} part={props.part} id={`${props.id}-pe`} disabled={props.disabled} />
        </Show>
        <AskNoteChips ask={askId()} part={pid()} />
        <Switch>
          <Match when={k() === "page" && str(s().page)}>
            <PageReview page={str(s().page)} id={`${props.id}-pg`} live full watch={props.watch} ask={askId()} noteTo={{ kind: "ask", ask: askId(), part: pid() }} />
          </Match>
          <Match when={k() === "draft"}>
            <Show when={str(s().quoted)}>
              <blockquote class="qt akv-qt">
                <Words text={str(s().quoted)} id={`${props.id}-qt`} class="akm" />
              </blockquote>
            </Show>
            <DraftEditor ask={askId()} part={props.part} class="rp-p drf" label={`Draft to ${str(s().recipient)}`} />
          </Match>
          <Match when={OWN.has(k())}>
            <div class="ask akv-ctl">
              <div class="pt">
                <PartControls ask={askId()} title={str(props.ask.title)} part={props.part} first always={false} words={words()} beforeSend={props.beforeSend} ensureActive={props.ensureActive} />
              </div>
            </div>
          </Match>
        </Switch>
        {/* A `model` part: the unified picker, its suggestion chosen; Answer in words and Skip this one as links. */}
        <Show when={k() === "model"}>
          <Show when={!st().words && !st().skipped}>
            <ModelChoice ask={askId()} part={props.part} id={`${props.id}-mp`} disabled={props.disabled} fault={props.fault === "pick"} />
          </Show>
          <Show when={st().skipped}>
            <p class="q akfu-note">Skipped</p>
          </Show>
          <Show when={(words() && !st().skipped) || props.part.required === false}>
            <p class="acts aki-alt">
              <Show when={words() && !st().skipped}>
                <button type="button" class="lk" onClick={() => hold(askId(), pid(), st().words ? { open: false, picked: [], why: "" } : { open: true, picked: [WORDS], why: "" })}>
                  {st().words ? "Pick a model instead" : "Answer in words"}
                </button>
              </Show>
              <Show when={props.part.required === false}>
                <button type="button" class="lk" onClick={() => hold(askId(), pid(), { picked: st().skipped ? [] : [SKIP], open: false, why: "" })}>
                  {st().skipped ? "Answer this one" : "Skip this one"}
                </button>
              </Show>
            </p>
          </Show>
        </Show>
        {/* A `text` part that starts filled: its proposal, edited in place, is the answer. */}
        <Show when={k() === "text" && initialOf(props.part) && !h().open}>
          <ProposalText ask={askId()} part={props.part} id={`${props.id}-pt`} disabled={props.disabled} />
        </Show>
        {/* A `file` part: the upload control, and its ways out: Answer in words instead, Skip this one. */}
        <Show when={k() === "file"}>
          <Show when={!st().words && !st().skipped}>
            <FileUpload ask={askId()} part={props.part} id={`${props.id}-up`} disabled={props.disabled} fault={props.fault === "file" && !st().value ? "Upload a file" : undefined} />
          </Show>
          <Show when={st().skipped}>
            <p class="q akfu-note">Skipped</p>
          </Show>
          <Show when={(words() && !st().skipped) || props.part.required === false}>
            <p class="acts akfu-alt">
              <Show when={words() && !st().skipped}>
                <button type="button" class="lk" onClick={() => hold(askId(), pid(), { open: !st().words, picked: [], why: "" })}>
                  {st().words ? "Upload a file instead" : "Answer in words instead"}
                </button>
              </Show>
              <Show when={props.part.required === false}>
                <button type="button" class="lk" onClick={() => hold(askId(), pid(), { picked: st().skipped ? [] : [SKIP], open: false, why: "" })}>
                  {st().skipped ? "Answer this one" : "Skip this one"}
                </button>
              </Show>
            </p>
          </Show>
        </Show>
        <Show when={props.fault === "pick" && !st().value && !st().skipped}>
          <p class="akq-er" role="alert">
            Pick one
          </p>
        </Show>
        <Show when={rows().length}>
          <Options
            name={groupName(`aq-${askId()}-${pid()}`)}
            legend={headingOf(props.part)}
            choices={rows()}
            recommended={str(props.part.recommended) || null}
            picked={picked()}
            several={several()}
            onPick={pick}
            after={(option) => (
              <ReviewBlocks
                blocks={options(props.part).find((o) => str(o.id) === option)?.blocks}
                ask={askId()}
                part={pid()}
                thread={props.thread}
                id={`${props.id}-o-${option}`}
                live
              />
            )}
          />
        </Show>
        <Show when={field()}>
          {(f) => <Field ask={askId()} part={pid()} words={f() === "words"} id={`${props.id}-f`} class="akq-f" fallback={k() === "text" ? str(props.part.recommended) : undefined} />}
        </Show>
        <Show when={props.fault === "words" && !st().value}>
          <p class="akq-er" role="alert">
            Write your answer
          </p>
        </Show>
        {/* Why the hub did not take this question's answer (a row's tick, a Send), where it is answered again. One
            question says it in the answer bar instead. */}
        <Show when={props.n !== null}>
          <Refused why={str(h().why)} />
        </Show>
      </div>
    </section>
  );
}

/** The bar's one line of what happens next, for a one-question ask: notes that go back, where a draft goes. */
export function nextLine(q: QState): string {
  const s = spec(q.part);
  const k = kindOf(q.part);
  if (q.skipped) return "";
  if (q.sendsNotes) return NOTES_NEXT;
  // What a picked option does is said under it, where it was picked, never again over the button that names it.
  if (q.value?.kind === "chosen") return "";
  // A part a yes or a no answers, with notes of the member's: the no first, sending them back.
  if (q.notes > 0 && VERDICTS.has(k)) return NOTES_NEXT;
  // An approval's Does is said once, in its lead (PartLead), never again over the bar.
  if (k === "draft") return str(s.recipient) ? `Goes to ${str(s.recipient)} as it reads now.` : "";
  return "";
}

/** A pressed chip comes to its line's middle, its neighbours in reach. The line alone scrolls: `scrollIntoView` could move the pane too, under the jump. */
const centreChip = (chip: HTMLElement, behavior: ScrollBehavior = lessMotion() ? "instant" : "smooth") => {
  const line = chip.parentElement!;
  const l = line.getBoundingClientRect();
  const c = chip.getBoundingClientRect();
  line.scrollBy({ left: c.left + c.width / 2 - (l.left + l.width / 2), behavior });
};

/**
 * A chip the keyboard reaches stands clear of the line's faded ends. The line's `scroll-padding-inline` alone does not
 * do it: Chromium's focus scroll takes a chip with enough of it in sight as seen, and leaves its end under the fade.
 * At once, as that scroll is. A pointer's focus moves nothing, so a press lands on the chip it began on.
 */
const clearChip = (chip: HTMLElement) => {
  if (!chip.matches(":focus-visible")) return;
  const line = chip.parentElement!;
  const pad = parseFloat(getComputedStyle(line).scrollPaddingInlineStart) || 0;
  const l = line.getBoundingClientRect();
  const c = chip.getBoundingClientRect();
  if (c.left < l.left + pad || c.right > l.right - pad) centreChip(chip, "instant");
};

/** The answer bar, docked at the ask's foot. */
export function AnswerBar(props: {
  ask: Row;
  qs: QState[];
  /** Numbered as the ledger numbers them, for the read-back. */
  numbers: Map<string, number>;
  busy: boolean;
  /** A file is still on its way up: nothing is sent until it is. */
  uploading?: boolean;
  /** A mic in the ask records or writes down (`dictatingIn`): nothing is sent from under it. */
  dictating?: boolean;
  why: string;
  always: boolean;
  /** Sends the one question's verdict, or (with no value) whatever is picked; on several questions, every answer. */
  onSend: (e: MouseEvent, verdict?: "yes" | "no" | "always") => void;
  onJump: (part: string, by: "pointer" | "key") => void;
}): JSX.Element {
  const askId = () => str(props.ask.id);
  const one = () => (props.qs.length === 1 ? props.qs[0]! : null);
  const held = () => props.busy || !!props.uploading || !!props.dictating;
  /** A page's What changes? is open in the bar (`.is-req`): A and the Review queue's Enter put the caret in it, never send. */
  const [requestPrompt, setRequestPrompt] = createSignal(false, { ownedWrite: true });
  return (
    <div class={{ akb: true, "is-req": requestPrompt() }} role="group" aria-label="Your answer">
      <Show when={props.uploading}>
        <p class="akb-up" role="status">
          Uploading…
        </p>
      </Show>
      <Show
        when={one()}
        fallback={
          <>
            {/* One line of chips, however many questions and however long an answer: it scrolls sideways on purpose. */}
            <p class="akb-rb" data-scroll-x="">
              <For each={props.qs}>
                {(q) => (
                  <button
                    type="button"
                    class="lk akb-i"
                    title={readBack(q)}
                    data-empty={!q.value && !q.skipped && !q.sendsNotes ? "" : undefined}
                    onFocus={(e) => clearChip(e.currentTarget)}
                    onClick={(e) => {
                      centreChip(e.currentTarget);
                      props.onJump(str(q.part.id), e.detail > 0 ? "pointer" : "key");
                    }}
                  >
                    <span class="n num">{props.numbers.get(str(q.part.id))}</span>
                    <span class="t">{readBack(q)}</span>
                  </button>
                )}
              </For>
            </p>
            <div class="acts akb-acts">
              <button type="button" class="btn pri" data-hold="" disabled={held()} onClick={(e) => props.onSend(e)}>
                {((n) => (n === 1 ? "Send 1 answer" : `Send ${n} answers`))(props.qs.filter((q) => q.value).length)}
              </button>
              <Refused why={props.why} />
            </div>
          </>
        }
      >
        {(q) => {
          const k = () => kindOf(q().part);
          const pid = () => str(q().part.id);
          const h = () => heldOf(askId(), pid());
          const verdict = () => VERDICTS.has(k()) && !h().open;
          const labels = () => verdictLabels(q().part, q().notes, askId());
          const rec = () => str(q().part.recommended);
          // What Always grants, said under the bar and read with its button (main's 4eeb7a1c5, on the card too).
          const scopeId = alwaysId();
          const always = () => props.always && (k() === "approve" || k() === "change") && verdict();
          // The filled verdict: Send notes while notes of the member's wait, else the asker's recommendation, else yes.
          const filled = () => (q().notes > 0 ? "no" : rec() === "no" ? "no" : "yes");
          const wordsField = () => k() === "text" || q().words;
          // A text part that starts filled has its proposal above, as its field: the bar holds only its button.
          const proposalAbove = () => k() === "text" && !!initialOf(q().part) && !heldOf(askId(), pid()).open;
          // The comment's chips run under the whole bar, never in the field's column beside the buttons: the field
          // and the buttons stay level, and a phone's bar stays low over the question.
          const [said, setSaid] = createSignal("", { ownedWrite: true });
          let area: HTMLTextAreaElement | undefined;
          // Where the bar is narrow, the comment folds to its icon beside the buttons, and the bar keeps one line. Never
          // the answer's own words (Your answer), and never a bar with no field.
          const hasField = () => !OWN.has(k()) && !proposalAbove();
          const fieldId = () => `akb-${askId()}-f`;
          const fold = commentFold({ ask: askId, part: pid, can: () => hasField() && !wordsField() });
          // A page's Request changes with nothing written asks what to change first (bugs/triage #41004): the comment
          // opens (unfolded where the bar is narrow) as What changes?, with Cancel beside Request changes, which sends.
          const canPrompt = () => k() === "page" && hasField() && !wordsField();
          const prompting = () => requestPrompt() && canPrompt() && verdict() && q().notes <= 0;
          let sendNo: HTMLButtonElement | undefined;
          /** When it opened: a pointer's press on its send within `HOLD` of that is the double tap's second, never a no. */
          let promptAt = 0;
          createEffect(pid, () => {
            setRequestPrompt(false);
          });
          // Notes arriving (Send notes takes the no), or the part no longer asked as a page: the prompt is closed for good.
          createEffect(prompting, (on) => {
            if (!on && requestPrompt()) setRequestPrompt(false);
          });
          const requestNo = (e: MouseEvent) => {
            if (canPrompt() && shouldPromptForChanges({ notes: q().notes, hasComment: commentHeld(h()), composerOpen: prompting() })) {
              promptAt = performance.now();
              setRequestPrompt(true);
              flush();
              if (fold.folded()) fold.toggle();
              area?.scrollIntoView({ block: "nearest" });
              area?.focus({ preventScroll: true });
              return;
            }
            props.onSend(e, "no");
          };
          /** Cancel (or Escape): What changes? closes, what was typed in it dropped, and the focus back on Request changes. */
          const cancelPrompt = () => {
            setRequestPrompt(false);
            hold(askId(), pid(), { note: undefined, dictated: undefined });
            flush();
            if (fold.open() && !commentHeld(heldOf(askId(), pid()))) fold.toggle();
            flush();
            document.querySelector<HTMLButtonElement>(`.akb [data-req="${CSS.escape(fieldId())}"]`)?.focus({ preventScroll: true });
          };
          /** Escape anywhere in the row (the field, Cancel, the send, the mic) closes the prompt, never the ask behind. */
          const promptKey = (e: KeyboardEvent) => {
            if (!prompting() || e.isComposing || e.defaultPrevented) return;
            if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              cancelPrompt();
            } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && e.target instanceof HTMLTextAreaElement) {
              e.preventDefault();
              if (str(heldOf(askId(), pid()).note).trim() && sendNo && !sendNo.disabled) sendNo.click();
            }
          };
          const pickLabel = () => {
            if (q().sendsNotes) return sendNotesLabel(q().notes);
            if (q().words || k() === "text") return "Send answer";
            if (k() === "file") return fileSendLabel(q().files.length);
            const v = q().value;
            if (v?.kind !== "chosen") return "Choose";
            const ids = (v.options as string[] | undefined) ?? [];
            return ids.length > 1 ? `Choose ${ids.length}` : readBack(q());
          };
          return (
            <>
              <Show when={nextLine(q())}>
                <p class="akb-next">{nextLine(q())}</p>
              </Show>
              <div class="akb-row" data-alone={proposalAbove() ? "" : undefined} data-fold={fold.folded() ? "" : undefined} onKeyDown={promptKey}>
                <Show when={hasField()}>
                  <Field
                    ask={askId()}
                    part={pid()}
                    words={wordsField()}
                    id={fieldId()}
                    class="akb-f"
                    fallback={k() === "text" ? str(q().part.recommended) : undefined}
                    chips={{ said: setSaid, area: (el) => (area = el) }}
                    fold={fold}
                    prompt={prompting() ? "What changes?" : undefined}
                    onKey={promptKey}
                  />
                </Show>
                <div class="acts akb-acts">
                  <Show
                    when={!prompting()}
                    fallback={
                      <>
                        <button
                          type="button"
                          class="btn"
                          disabled={held()}
                          onClick={(e) => {
                            // The double tap that opened it lands its second press here too (the buttons moved under
                            // the pointer): the prompt it just opened stays.
                            if (e.detail > 0 && clickStart(e) < promptAt + HOLD) return;
                            cancelPrompt();
                          }}
                        >
                          Cancel
                        </button>
                        <button
                          type="button"
                          ref={(el) => (sendNo = el)}
                          class={str(h().note).trim() ? "btn pri" : "btn"}
                          data-hold=""
                          disabled={held()}
                          onClick={(e) => {
                            if (e.detail > 0 && clickStart(e) < promptAt + HOLD) return;
                            props.onSend(e, "no");
                          }}
                        >
                          {labels().no}
                        </button>
                      </>
                    }
                  >
                    <CommentIcon fold={fold} field={fieldId()} />
                    <Show
                      when={verdict()}
                      fallback={
                        <Show when={!OWN.has(k())}>
                          <button type="button" class="btn pri" data-hold="" disabled={held()} onClick={(e) => props.onSend(e)}>
                            {pickLabel()}
                          </button>
                          <Show when={VERDICTS.has(k())}>
                            <button type="button" class="lk" onClick={() => hold(askId(), pid(), { open: false })}>
                              Use the buttons
                            </button>
                          </Show>
                        </Show>
                      }
                    >
                      {/* The filled verdict first: Send notes with notes of the member's, or the asker's recommendation. */}
                      <Show when={filled() === "no"}>
                        <button type="button" class="btn pri" data-hold="" data-req={canPrompt() ? fieldId() : undefined} disabled={held()} onClick={requestNo}>
                          {labels().no}
                        </button>
                      </Show>
                      <button type="button" class={filled() === "yes" ? "btn pri" : "btn"} data-hold="" disabled={held()} onClick={(e) => props.onSend(e, "yes")}>
                        {labels().yes}
                      </button>
                      <Show when={always()}>
                        <button type="button" class="btn" data-hold="" disabled={held()} aria-describedby={scopeId} onClick={(e) => props.onSend(e, "always")}>
                          Always
                        </button>
                      </Show>
                      <Show when={filled() !== "no"}>
                        <button type="button" class="btn" data-hold="" data-req={canPrompt() ? fieldId() : undefined} disabled={held()} onClick={requestNo}>
                          {labels().no}
                        </button>
                      </Show>
                      <Show when={wordsTaken(props.ask, q().part)}>
                        <button type="button" class="lk" onClick={() => hold(askId(), pid(), { open: true })}>
                          Answer in words
                        </button>
                      </Show>
                    </Show>
                  </Show>
                  <Refused why={props.why} />
                </div>
              </div>
              <Show when={!OWN.has(k())}>
                <NoteChips ask={askId()} part={pid()} said={said()} back={() => (fold.folded() ? fold.back() : area)} class="akb-chips" />
              </Show>
              <Show when={always()}>
                <AlwaysScope id={scopeId} ask={askId()} part={q().part} row={props.ask} />
              </Show>
            </>
          );
        }}
      </Show>
    </div>
  );
}

/**
 * What changes? (bugs/triage #41004): drawn in place of a pinned file's answers once Request changes is pressed with
 * nothing written yet. The field comes first and the buttons after it, so a stray second tap lands in the field, never
 * on the send. Typed or spoken (a quiet mic, as a comment's); Request changes fills once there are words, and sends
 * either way; ⌘/Ctrl+Enter sends words; Escape (or Cancel) closes it, the overlay and the ask left where they are.
 */
export function RequestComposer(props: RequestComposerProps): JSX.Element {
  let field: HTMLTextAreaElement | undefined;
  let send: HTMLButtonElement | undefined;
  const voice = useVoiceHost();
  onCleanup(() => field && props.area(field, false));
  const grow = (el: HTMLTextAreaElement) => {
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
    el.style.overflowY = el.scrollHeight > 160 ? "auto" : "hidden";
  };
  // The other place it is drawn (the column, the overlay's foot) typed: this one shows it too.
  createEffect(
    () => props.text,
    (v) => {
      if (!field) return;
      if (field.value !== v) field.value = v;
      grow(field);
    },
  );
  const filled = () => !!props.text.trim();
  /**
   * When it opened: a pointer's press on its send that began within `HOLD` of that is the second tap of the double tap
   * that opened it (the send drawn under the finger), never a request (`focusQueue.ts`'s press guard). A key's never is.
   */
  const openedAt = performance.now();
  /** Escape anywhere in it (the field, Cancel, the send, the mic) closes it, never the overlay or the ask behind. */
  const onKey = (e: KeyboardEvent) => {
    if (e.isComposing || voice.on()) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      props.onCancel();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && e.target === field) {
      e.preventDefault();
      if (filled() && send && !send.disabled) send.click();
    }
  };
  return (
    <div class={["akp-req", { "is-line": props.line }]} onKeyDown={onKey}>
      <div class={{ anote: true, "akp-req-f": true, "vcb-rec": voice.on() }} data-voice-phase={voice.on() ? voice.phase() : undefined}>
        <textarea
          ref={(el) => {
            field = el;
            props.area(el, true);
            el.value = props.text;
          }}
          rows={props.line ? 1 : 2}
          aria-label="What changes?"
          placeholder="What changes?"
          onInput={(e) => (grow(e.currentTarget), props.onText(e.currentTarget.value, false), voice.clearNotice())}
        />
        <VoiceButton
          id={voice.mic}
          quiet
          onText={(w) => {
            if (!field) return;
            insertAt(field, w);
            props.onText(field.value, true);
            grow(field);
            field.focus();
          }}
          thread={props.thread}
          project={props.project}
          scoped
        />
        <VoiceBar host={voice} field={() => field} />
      </div>
      <VoiceNotice host={voice} />
      <div class="akp-req-acts">
        <button
          type="button"
          class="btn"
          disabled={props.busy}
          onClick={(e) => {
            // The double tap that opened it never closes it again with its second press.
            if (e.detail > 0 && clickStart(e) < openedAt + HOLD) return;
            props.onCancel();
          }}
        >
          Cancel
        </button>
        <button
          type="button"
          ref={(el) => (send = el)}
          class={filled() ? "btn pri" : "btn"}
          disabled={props.busy || voice.on()}
          onClick={(e) => {
            if (e.detail > 0 && clickStart(e) < openedAt + HOLD) return;
            props.onSend(e);
          }}
        >
          Request changes
        </button>
      </div>
      <Refused why={props.why} />
    </div>
  );
}
