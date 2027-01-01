// An outward draft (`PartSpec::OutwardDraft`, NI-P3): an email, a calendar invite or a message an integration sends
// once the member approves it (NI-W5: Email, Google Workspace, Fastmail, Apple Calendar, Calendar & Contacts). It is
// drawn as what it is, read as whoever gets it will read it, and any of it is pressed to change it.
//
// An email: its envelope (From, To, Cc), its subject as its title, its words across the whole card, its files under
// them. An invite: the day it starts on a leaf beside its title, then when and where, who is asked, and its notes. Both
// stand on one edge: only the envelope's labels take a column of their own, and nothing is pulled out of line to fit.
// Recipients read as words, not as controls. Pressing their row (or its +) opens it in place: one person a line, each
// with its own Remove, and a field under them; leaving the row puts the words back. The subject and the body are fields
// that look like the text they hold and grow with it, so an email is read to its end before it is sent.
//
// One press sends: Send email (Send invite) saves what is still unsaved first as one `ask.edit` (`kind:
// "outward_draft"`, only what changed, attachments taken off by their place in the hub's own list), then answers yes,
// and the hub sends exactly what it then holds. Reset edits puts the draft back as the hub holds it. Settled, the same
// card says where its actions were how its outward action went (the synced `outward_action` row): Sending, then Sent
// with Logged, or Not sent or Not confirmed; Approved while the yes waits, Not sent for a no or a lapsed yes; and Edited
// where the member changed it. Nothing the member approves is ever cut short. One component for an ask's page in Inbox and for
// its card, as `SpendApprovalPart.tsx` is. No sentence for a state, no status dot, no mid-dot, no raw id.
//
// An edit is measured from where it began (its `base`: the revision then, and the attachments then): it is sent with
// that revision, and a list of attachments that moved under it refuses its removals (`Draft changed`) rather than taking
// off whatever now sits in a place. Saved, the edit stays drawn (fields held) until the part itself reads it, so nothing
// typed in the meantime is built on the draft from before. Settled, the part draws what the hub holds, never an edit.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup } from "solid-js";
import { isImeComposing } from "../kit/ime";
import { afterFonts } from "../md/codeStop";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { send, useRow } from "../sync";
import { Btn, Chip } from "../kit";
import { Ic, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { hapticNotify } from "../platform/haptics";
import { expectRev } from "./expect";
import { heldOf, refusedAsRewritten } from "./held";
import { REWRITTEN, isRewrittenRefusal } from "./refusal";
import { addRecipients, answeredRev, attachmentsKey, channelIcon, channelWord, draftDone, draftHeading, editDirty, editFault, editOf, endsRecipient, fieldLabels, integrationLabel, isAddress, personOf, readOutwardDraft, saveStep, sendFailed, sendLabel, sizeWords, startDay, wholeRows, withTyped } from "./outwardDraft";
import type { DraftEdit, OutwardAttachment } from "./outwardDraft";
import { mimeWord } from "./preflightApproval";
import { answerOnce, openPinned } from "./PreflightApprovalPart";
import { OutwardDraftPartLegacy } from "./OutwardDraftPartLegacy";
import { outwardDraftsOffered } from "./outwardDraftOffered";
import { InFoot } from "./InFoot";
import type { BeforeSend, EnsureActive, OwnSent } from "./AskCard";
import "../design/ni-p3-asks.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

export { isOutwardDraftPart } from "./outwardDraft";

let drawn = 0;

/** How long a saved edit is held while the part catches up, at most: past it the part's own draft is drawn again. */
const SAVED_HOLD_MS = 10_000;

export interface OutwardDraftPartProps {
  ask: Row;
  part: Row;
  /** Inside a card (a thread's, the Inbox's): its own row's way out (Open thread, Dismiss) beside the actions. */
  inline?: boolean;
  /** The part's heading level; false when the page draws it already. */
  heading?: "h3" | "h4" | false;
  /** Answerable here now: the member's, open, nothing settling. Not: the draft read alone. */
  live: boolean;
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending. */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, answered first where they are not yet (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
  /** Told as its answer goes (`OwnSent`). */
  onSent?: OwnSent;
  /** Whether an edit can still be saved when it is sent: the hub takes one only on an open ask. Left out, it can. */
  canEdit?: boolean;
  /** Whether an edit can be saved with nothing sent: the hub takes one only to a part it asks. Left out, it can. */
  canSaveEdits?: boolean;
  /** The page's foot, once drawn: its answers stand there, where every ask's are. Left out, at the card's end. */
  foot?: HTMLElement | null;
}

/** Said when edits begun can no longer be saved: the ask was answered under them. Nothing goes until they are reset. */
const EDITS_LATE = (): string => t("asks.out.cantSave");

/** A fact longer than this takes the whole row instead of half of it. */
const HALF_ROW = 34;

/**
 * A field as tall as its words, where the engine does not size it itself (`field-sizing`, new to WebKit): what is
 * approved is never cut, nor scrolled inside a box of its own. Measured again when its words change from anywhere (typed,
 * Reset edits, another device's edit: `words`), when its width does (a pane resized, a tablet turned), and once a web
 * font is in (`afterFonts`): its words may then take fewer lines in a box no wider. The page never moves for the
 * measuring alone: the block the field stands in keeps its height meanwhile.
 */
function fitted(words: () => string): (el: HTMLTextAreaElement) => void {
  if (globalThis.CSS?.supports?.("field-sizing", "content")) return () => {};
  let el: HTMLTextAreaElement | undefined;
  const fit = () => {
    if (!el?.isConnected) return;
    // At `auto` the field is a few rows tall. Were the page that much shorter for a moment, a reader near its end would
    // be moved up by the difference, and left there.
    const block = el.parentElement;
    if (block) block.style.minHeight = `${block.offsetHeight}px`;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
    if (block) block.style.minHeight = "";
  };
  let width = 0;
  const seen =
    typeof ResizeObserver === "undefined"
      ? undefined
      : new ResizeObserver(() => {
          if (!el || el.clientWidth === width) return;
          width = el.clientWidth;
          fit();
        });
  let fonts: (() => void) | undefined;
  onCleanup(() => {
    seen?.disconnect();
    fonts?.();
    el = undefined;
  });
  createEffect(words, () => void requestAnimationFrame(fit));
  return (at) => {
    seen?.disconnect();
    fonts?.();
    el = at;
    seen?.observe(at);
    requestAnimationFrame(() => {
      if (el !== at) return;
      fit();
      // Once it is in the page, so that its own typeface can be read and asked for by name, with its words: in WebKit
      // nothing else may tell of a font the page did not preload.
      const { fontWeight, fontFamily } = getComputedStyle(at);
      fonts?.();
      fonts = afterFonts(at, () => fit(), undefined, `${fontWeight} 1em ${fontFamily}`, at.value || undefined);
    });
  };
}

/** An address: too long for its line, it parts at its @ before anywhere else. */
function AddressWords(props: { address: string }): JSX.Element {
  const at = () => Math.max(0, props.address.lastIndexOf("@"));
  return (
    <>
      {props.address.slice(0, at())}
      <wbr />
      {props.address.slice(at())}
    </>
  );
}

/**
 * Someone it goes to: their name, then the address in the second colour; the address alone where there is no name.
 * `end` is what parts them from the next, kept on the address's own last line.
 */
function PersonWords(props: { entry: string; end?: string }): JSX.Element {
  const who = () => personOf(props.entry);
  return (
    <Show
      when={who().name}
      fallback={
        <>
          <AddressWords address={who().address} />
          {props.end}
        </>
      }
    >
      <span class="od-name">{who().name}</span>{" "}
      <span class="od-addr">
        <AddressWords address={who().address} />
        {props.end}
      </span>
    </Show>
  );
}

/** A change to one list of recipients, applied to the list as written so far (`change`). */
type ListChange = (was: string[]) => string[];

/**
 * One line of the envelope that names people. Read, it is words. Pressed (anywhere on it, or its +), it opens in place:
 * each person a line with their own Remove, the first of them where it was read, and a field under them that adds what
 * is typed into it (at a comma, at Enter, or as the row is left; Send takes in what is still typed). `typed` is held by
 * the part, so it can.
 */
function People(props: { id: string; label: string; list: string[]; edit: boolean; held: boolean; anyone: boolean; typed: string; onTyped: (v: string) => void; onChange: (next: ListChange) => void }): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  const editing = () => props.edit && open();
  let row: HTMLDivElement | undefined;
  let field: HTMLInputElement | undefined;
  const commit = () => {
    const t = props.typed;
    if (!t.trim()) return;
    props.onChange((was) => addRecipients(was, t));
    props.onTyped("");
  };
  const start = () => {
    if (!props.edit || props.held) return;
    // Open already (a press beside its words): the caret goes back to the field, and the row stays.
    if (!open()) {
      setOpen(true);
      flush();
    }
    field?.focus({ preventScroll: true });
  };
  /** A press on the row's words. Words picked out of it to copy are not one; its + opens it whatever is selected. */
  const pressed = () => {
    if (globalThis.getSelection?.()?.isCollapsed ?? true) start();
  };
  const finish = (back = false) => {
    commit();
    setOpen(false);
    if (!back) return;
    flush();
    row?.querySelector<HTMLButtonElement>(".od-plus")?.focus({ preventScroll: true });
  };
  // Left: its words again. While a press is still down it waits for its end, as the row closing moves what is under it:
  // a press that began on Send lands on Send.
  let pressing = false;
  const down = () => (pressing = true);
  const up = () => (pressing = false);
  const LEFT = ["pointerup", "pointercancel"] as const;
  if (typeof document !== "undefined") {
    document.addEventListener("pointerdown", down, true);
    for (const e of LEFT) document.addEventListener(e, up, true);
    onCleanup(() => {
      document.removeEventListener("pointerdown", down, true);
      for (const e of LEFT) document.removeEventListener(e, up, true);
    });
  }
  const close = () => {
    // The card gone meanwhile: nothing to close, and no press to wait for (its end is no longer heard here).
    if (!row?.isConnected) return;
    // Asked for before the press began, and run late: it waits as well.
    if (pressing) return onceUp();
    if (open() && !row.contains(document.activeElement)) finish();
  };
  const onceUp = () => {
    const ended = () => {
      for (const e of LEFT) document.removeEventListener(e, ended, true);
      setTimeout(close, 0);
    };
    for (const e of LEFT) document.addEventListener(e, ended, true);
  };
  const left = () => (pressing ? onceUp() : void setTimeout(close, 0));
  const off = (r: string) => {
    props.onChange((was) => was.filter((x) => x !== r));
    field?.focus({ preventScroll: true });
  };
  return (
    <div class="od-f od-row" ref={(el) => (row = el)} data-edit={props.edit ? "" : undefined} data-open={editing() ? "" : undefined} onClick={pressed} onFocusOut={left}>
      <span class="od-k" id={`${props.id}-k`}>
        {props.label}
      </span>
      <Show
        when={editing()}
        fallback={
          <>
            <div class="od-v" role="group" aria-labelledby={`${props.id}-k`}>
              <For each={props.list}>
                {(r, i) => (
                  <>
                    <span class="od-who" data-bad={props.edit && !props.anyone && !isAddress(r) ? "" : undefined}>
                      <PersonWords entry={r} end={i() < props.list.length - 1 ? "," : ""} />
                    </span>{" "}
                  </>
                )}
              </For>
            </div>
            <Show when={props.edit}>
              <button type="button" class="od-round od-plus" aria-label={t("asks.editWhat", { what: props.label })} title={t("asks.editWhat", { what: props.label })} disabled={props.held} onClick={start}>
                <Ic i="i-plus" class="u-ic" />
              </button>
            </Show>
          </>
        }
      >
        <ul class="od-list" aria-labelledby={`${props.id}-k`}>
          <For each={props.list}>
            {(r) => (
              <li class="od-one">
                <span class="od-who">
                  <PersonWords entry={r} />
                </span>
                {/* The press leaves the caret in the field, so the row stays open under it. */}
                <button type="button" class="od-round od-x" data-tip={t("asks.removeTip")} aria-label={t("asks.removeWhat", { name: r })} disabled={props.held} onMouseDown={(e) => e.preventDefault()} onClick={() => off(r)}>
                  <Ic i="i-x" class="u-ic" />
                </button>
              </li>
            )}
          </For>
          <li class="od-one">
            <input
              ref={(el) => (field = el)}
              class="od-in od-add"
              type="text"
              inputmode="email"
              autocomplete="off"
              autocorrect="off"
              autocapitalize="off"
              spellcheck="false"
              enterkeyhint="done"
              aria-label={t("asks.out.addTo", { field: props.label })}
              placeholder={t("asks.out.addAddress")}
              disabled={props.held}
              value={props.typed}
              onInput={(e) => {
                const v = e.currentTarget.value;
                // A comma or a semicolon typed, or a list pasted: what is before it is a recipient (never inside a
                // name still open: `"Doe, Alex" <alex@…>`).
                if (endsRecipient(v)) {
                  props.onChange((was) => addRecipients(was, v));
                  props.onTyped("");
                  e.currentTarget.value = "";
                } else props.onTyped(v);
              }}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  // Typed: added, and the field ready for the next. Nothing typed: done.
                  if (props.typed.trim()) commit();
                  else finish(true);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  props.onTyped("");
                  setOpen(false);
                  flush();
                  row?.querySelector<HTMLButtonElement>(".od-plus")?.focus({ preventScroll: true });
                } else if (e.key === "Backspace" && !e.repeat && !props.typed && props.list.length) props.onChange((was) => was.slice(0, -1)); // a press each: held down, it never empties the line
              }}
            />
          </li>
        </ul>
      </Show>
    </div>
  );
}

/** An outward draft: the card below on a hub that sends it, and the one from before on any other. */
export function OutwardDraftPart(props: OutwardDraftPartProps): JSX.Element {
  return (
    <Show when={outwardDraftsOffered()} fallback={<OutwardDraftPartLegacy {...props} />}>
      <OutwardDraftCard {...props} />
    </Show>
  );
}

function OutwardDraftCard(props: OutwardDraftPartProps): JSX.Element {
  const id = `odp-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const x = createMemo(() => readOutwardDraft(props.part.spec, props.part));
  const answer = () => props.part.answer as Row | undefined;
  const canEdit = () => props.canEdit !== false && str(props.ask.state) !== "answered";
  const editing = () => props.live && !answer() && canEdit();
  /** Edits begun, and no longer to be saved: never sent as if they were not there. */
  const stranded = () => !answer() && !canEdit() && (dirty() || !!typedTo().trim() || !!typedCc().trim());

  // The member's edit, over the draft as the hub holds it: none until something changes. Where it began (`base`), and
  // the edit last saved while the part catches up (`saved`).
  const [edit, setEdit] = createSignal<DraftEdit | null>(null, { ownedWrite: true });
  const [base, setBase] = createSignal<{ rev?: number; attachments: string } | null>(null, { ownedWrite: true });
  const [saved, setSaved] = createSignal<{ edit: DraftEdit; rev?: number; at: number } | null>(null, { ownedWrite: true });
  const [typedTo, setTypedTo] = createSignal("", { ownedWrite: true });
  const [typedCc, setTypedCc] = createSignal("", { ownedWrite: true });
  const [busy, setBusy] = createSignal<"" | "save" | "send" | "no">("");
  const [why, setWhy] = createSignal("");
  /** What the fields read: the edit while it is open; the hub's own draft once settled, or when read alone. */
  const now = (): DraftEdit => (editing() ? (edit() ?? editOf(x())) : editOf(x()));
  /** A saved edit the part does not read yet: drawn, held, never edited over. */
  const holding = () => !!saved() && edit() === saved()!.edit;
  const dirty = () => {
    const e = edit();
    return !!e && !holding() && editDirty(x(), e);
  };
  const change = (patch: Partial<DraftEdit> | ((was: DraftEdit) => Partial<DraftEdit>)) => {
    if (holding()) return;
    // Why the last press did not go is about the draft as it was then.
    setWhy("");
    if (!base()) setBase({ rev: expectRev(askId(), pid()).expect_rev, attachments: attachmentsKey(x()) });
    // Merged onto the edit as written so far, never as last read: two changes in one tick both stand (a Solid 2 write
    // is seen by its readers only once flushed).
    setEdit((prev) => {
      const was = prev ?? editOf(x());
      return { ...was, ...(typeof patch === "function" ? patch(was) : patch) };
    });
  };
  const forget = () => {
    setEdit(null);
    setBase(null);
    setSaved(null);
    setTypedTo("");
    setTypedCc("");
  };
  /** Reset edits: the draft as the hub holds it, and nothing said of the edit that is gone. */
  const reset = () => {
    forget();
    setWhy("");
  };

  // The saved edit goes once the part reads it (or its row has passed the revision it was saved at; or, at the latest,
  // after SAVED_HOLD_MS); an answer, from here or anywhere, ends the edit outright.
  createEffect(
    () => [saved(), x(), Number(props.ask.rev) || 0] as const,
    ([s, d, rev]) => {
      if (!s) return;
      const caught = !editDirty(d, s.edit) || (s.rev !== undefined && rev >= s.rev);
      if (caught) return void forget();
      const left = s.at + SAVED_HOLD_MS - Date.now();
      const t = setTimeout(() => saved() === s && forget(), Math.max(0, left));
      return () => clearTimeout(t);
    },
  );
  createEffect(
    () => !!answer(),
    (on) => {
      if (on) forget();
    },
  );

  /**
   * What keeps the draft from going, said as it stands. An address still being typed is not one yet: it is never called
   * wrong letter by letter (pressing Send takes it in and says so), and a whole one already counts.
   */
  const fault = () => (editing() && editFault(withTyped(now(), { to: typedTo(), cc: typedCc() }), x().channel) ? editFault(now(), x().channel) : "");

  /** The edit with what is still typed taken in, taken in for good. */
  const takeTyped = (): DraftEdit => {
    const e = withTyped(now(), { to: typedTo(), cc: typedCc() });
    if (typedTo().trim() || typedCc().trim()) {
      change({ to: e.to, cc: e.cc });
      setTypedTo("");
      setTypedCc("");
    }
    return e;
  };

  /**
   * Sends `e` where it changes the draft (`saveStep`): the revision to answer with after it, or why not. An edit saved
   * already, while the part has not caught up, is never sent twice: the answer goes with that save's revision.
   */
  const save = async (e: DraftEdit): Promise<{ why: string; rev: { expect_rev?: number } }> => {
    const step = saveStep({ draft: x(), edit: e, saved: saved(), base: base() });
    if (step.kind === "skip") return { why: "", rev: step.rev };
    if (step.kind === "none") return { why: "", rev: expectRev(askId(), pid()) };
    if (step.kind === "refuse") return { why: step.why, rev: {} };
    const rev = step.rev !== undefined ? { expect_rev: step.rev } : expectRev(askId(), pid());
    try {
      const r = await send("ask.edit", { ask: askId(), part: pid(), patch: step.patch, ...rev }).answer;
      if (!r.ok) {
        const reason = str((r as { reason?: unknown }).reason);
        if (isRewrittenRefusal(reason) || /updated while you were editing/i.test(reason)) {
          refusedAsRewritten(askId(), pid(), REWRITTEN());
          return { why: REWRITTEN(), rev: {} };
        }
        return { why: plainWords(reason, t("asks.out.notSaved")) || t("asks.out.notSaved"), rev: {} };
      }
      // Taken: drawn as saved, and held, until the part reads it. The answer that follows goes with its revision.
      const at = answeredRev(r);
      setEdit(e);
      setSaved({ edit: e, rev: at, at: Date.now() });
      return { why: "", rev: at !== undefined ? { expect_rev: at } : {} };
    } catch {
      return { why: t("asks.out.notSaved"), rev: {} };
    }
  };

  const onSend = async (ev: Event) => {
    if (busy()) return;
    if (stranded()) return;
    const e = takeTyped();
    const f = editFault(e, x().channel);
    if (f) return void setWhy(f);
    if (props.beforeSend && !props.beforeSend(ev, { kind: "yes" })) return;
    setBusy("send");
    setWhy("");
    const [ask, part] = [askId(), pid()];
    const first = await props.ensureActive?.({ kind: "yes" });
    if (first || askId() !== ask || pid() !== part) {
      setWhy(first ?? "");
      setBusy("");
      return;
    }
    const s = await save(e);
    // Its edit refused, rewritten under it or lost on the way: nothing went, felt as one refused (`warning`), as
    // AskCard's are. Sent, `answerOnce` feels it (`answerFelt`).
    if (s.why) hapticNotify("warning");
    const going = s.why ? null : answerOnce(ask, part, { kind: "yes" }, s.rev);
    if (going) props.onSent?.({ kind: "yes" }, going);
    setWhy(s.why || (await going) || "");
    setBusy("");
  };

  const onNo = async (ev: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(ev, { kind: "no" })) return;
    setBusy("no");
    setWhy("");
    const [ask, part] = [askId(), pid()];
    const stuck = await props.ensureActive?.({ kind: "no" });
    const going = stuck ? null : answerOnce(ask, part, { kind: "no" });
    if (going) props.onSent?.({ kind: "no" }, going);
    const w = stuck || (await going) || "";
    if (!w) forget();
    setWhy(w);
    setBusy("");
  };

  // How it went, once settled: its outward action's own row, kept current.
  const action = useRow("outward_action", () => (answer() ? x().outwardActionId : null));
  const done = () => draftDone(props.part, action());
  const failed = () => sendFailed(props.part, action());
  const labels = () => fieldLabels(x().channel);
  const invite = () => x().channel === "calendar_invite";
  /** Who it is sent as, and the integration that sends it, by its friendly name (never its id); the channel's where none is named. */
  const sender = () => x().fromLabel || x().profile;
  const via = () => integrationLabel(x().integration) || channelWord(x().channel);
  const starts = createMemo(() => startDay(x().eventMeta));
  const fitSubject = fitted(() => now().subject);
  const fitBody = fitted(() => now().body);
  const removed = (i: number) => now().removed.includes(i);
  const shown = createMemo(() => x().attachments.filter((a) => !removed(a.index)));
  /** The files that take a whole row, by index: read over those still attached, so one taken off leaves no hole. */
  const whole = createMemo(() => {
    const rows = wholeRows(shown().map((a) => a.name));
    return new Set(shown().flatMap((a, i) => (rows[i] ? [a.index] : [])));
  });
  /** Something still typed into To or Cc: an edit Reset puts back too. */
  const typing = () => !!typedTo().trim() || !!typedCc().trim();

  const H = (p: { children: JSX.Element }) =>
    props.heading === "h3" ? (
      <h3 class="nip-h" id={`${id}-h`}>
        {p.children}
      </h3>
    ) : (
      <h4 class="nip-h" id={`${id}-h`}>
        {p.children}
      </h4>
    );

  /** Its title: an email's subject, an invite's event. One line to the hub, as many here as it needs to be read whole. */
  const Title = () => (
    <div class="od-f">
      <Show when={editing()} fallback={<p class="od-title">{now().subject}</p>}>
        <textarea
          ref={fitSubject}
          class="od-in od-title"
          aria-label={labels().subject}
          placeholder={labels().subject}
          rows={1}
          maxlength={300}
          disabled={holding()}
          value={now().subject}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.preventDefault();
          }}
          onInput={(e) => {
            // A line break typed or pasted is a space.
            const v = e.currentTarget.value.replace(/[\r\n]+/g, " ");
            if (v !== e.currentTarget.value) e.currentTarget.value = v;
            change({ subject: v });
          }}
        />
      </Show>
    </div>
  );

  /** Who it is from and who it goes to: the one place labels take a column, as on any envelope. */
  const Envelope = () => (
    <div class="od-env">
      <div class="od-f od-row">
        <span class="od-k">{t("asks.out.from")}</span>
        {/* The integration at the far edge, on the first line of who it is from. In a narrow column the name keeps that
            line with it and the address takes the next one, on an email and an invite alike. */}
        <p class="od-v od-from">
          <span class="od-who">
            <PersonWords entry={sender() || via()} />
          </span>
          <Show when={sender()}>
            <Chip icon={channelIcon(x().channel)}>{via()}</Chip>
          </Show>
        </p>
      </div>
      <People id={`${id}-to`} label={labels().to} list={now().to} edit={editing()} held={holding()} anyone={x().channel === "message"} typed={typedTo()} onTyped={setTypedTo} onChange={(to) => change((was) => ({ to: to(was.to) }))} />
      <Show when={editing() || now().cc.length}>
        <People id={`${id}-cc`} label={labels().cc} list={now().cc} edit={editing()} held={holding()} anyone={x().channel === "message"} typed={typedCc()} onTyped={setTypedCc} onChange={(cc) => change((was) => ({ cc: cc(was.cc) }))} />
      </Show>
    </div>
  );

  /** A file: its name whole, its size (or its kind) under it. */
  const fileWords = (a: OutwardAttachment): JSX.Element => (
    <span class="od-file-w">
      <span class="od-file-n">{a.name}</span>
      <Show when={a.size !== null} fallback={<Show when={mimeWord(a.mediaType)}>{(m) => <span class="od-file-m">{m()}</span>}</Show>}>
        <span class="od-file-m num">{sizeWords(a.size)}</span>
      </Show>
    </span>
  );

  return (
    <section
      class={{ nip: true, "nip-od": true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }}
      id={id}
      data-part={pid()}
      data-kind="outward_draft"
      data-channel={x().channel}
      data-dirty={dirty() ? "" : undefined}
      data-unsaved={!answer() && !busy() && (dirty() || typing()) ? "" : undefined}
      aria-labelledby={props.heading ? `${id}-h` : undefined}
      aria-label={props.heading ? undefined : draftHeading(x().channel)}
    >
      <Show when={props.heading}>
        <H>{draftHeading(x().channel)}</H>
      </Show>
      <div class="od-card u-on-panel">
        <Show
          when={invite()}
          fallback={
            <>
              <Envelope />
              <Title />
            </>
          }
        >
          {/* An invitation: what and when first, then who. */}
          <div class="od-event">
            <span class="od-leaf" aria-hidden="true">
              <Show when={starts()} fallback={<Ic i="i-cal" class="u-ic" />}>
                {(day) => (
                  <>
                    <span class="od-leaf-m">{day().month}</span>
                    <span class="od-leaf-d num">{day().day}</span>
                  </>
                )}
              </Show>
            </span>
            <Title />
          </div>
          <Show when={x().eventMeta.length}>
            <dl class="od-when" aria-label={t("asks.out.schedule")}>
              <For each={x().eventMeta}>
                {(f) => (
                  <div data-wide={f.value.length > HALF_ROW ? "" : undefined}>
                    <dt>{f.label}</dt>
                    <dd class={{ num: true, "nip-emphasis": f.tone === "emphasis", "nip-fault": f.tone === "fault" }}>{f.value}</dd>
                  </div>
                )}
              </For>
            </dl>
          </Show>
          <Envelope />
        </Show>
        <div class="od-f">
          <Show when={editing()} fallback={<p class="od-body">{now().body}</p>}>
            <textarea ref={fitBody} class="od-in od-body" aria-label={labels().body} placeholder={labels().body} rows={3} disabled={holding()} value={now().body} onInput={(e) => change({ body: e.currentTarget.value })} />
          </Show>
        </div>
        <Show when={shown().length}>
          <ul class="od-files" aria-label={t("asks.attached")}>
            {/* Over the part's own list (one object each, kept while the part is the same), so taking one off keeps the
                others, and the focus, where they are. */}
            <For each={x().attachments}>
              {(a) => (
                <Show when={!removed(a.index)}>
                  <li class="od-file" data-wide={whole().has(a.index) ? "" : undefined}>
                    <Show
                      when={a.deliverable}
                      fallback={
                        <span class="od-file-o">
                          <Ic i="i-clip" class="u-ic" />
                          {fileWords(a)}
                        </span>
                      }
                    >
                      <button type="button" class="od-file-o" aria-label={t("asks.openWhat", { name: a.name })} onClick={() => openPinned({ deliverable: a.deliverable, title: a.name, revision: "", mediaType: a.mediaType }, props.ask)}>
                        <Ic i="i-doc" class="u-ic" />
                        {fileWords(a)}
                      </button>
                    </Show>
                    <Show when={editing()}>
                      <button type="button" class="od-round od-x" data-tip={t("asks.removeTip")} aria-label={t("asks.removeWhat", { name: a.name })} disabled={holding()} onClick={() => change((was) => ({ removed: [...was.removed, a.index] }))}>
                        <Ic i="i-x" class="u-ic" />
                      </button>
                    </Show>
                  </li>
                </Show>
              )}
            </For>
          </ul>
        </Show>
        <Show
          when={!answer()}
          fallback={
            <p class="nip-done od-foot">
              <Chip icon={done().tone === "ok" ? "i-check" : done().tone === "wait" ? "i-clock" : failed() ? "i-fault" : "i-minus"} class={done().tone === "ok" ? "nip-state nip-ok" : failed() ? "nip-state nip-failed" : "nip-state"}>
                {done().word}
              </Chip>
              <Show when={x().editedByMember}>
                <Chip icon="i-edit">{t("asks.out.edited")}</Chip>
              </Show>
              {/* Its outward action is kept as sent: named, never shown by its id. */}
              <Show when={done().logged}>
                <Chip icon="i-check" class="nip-ok">
                  {t("asks.out.logged")}
                </Chip>
              </Show>
            </p>
          }
        >
          <Show when={stranded() || (editing() && fault()) || why()}>
            <p class="nip-why" role={stranded() || why() ? "alert" : undefined}>
              {stranded() ? EDITS_LATE() : why() || fault()}
            </p>
          </Show>
          <InFoot foot={props.foot} when={props.live || !!props.trail || !!x().editedByMember}>
            <div class="nip-acts od-foot">
              {/* What answers it, and what undoes an edit of it, are one group; the card's ways out are the other. */}
              <span class="od-answers">
                <Show when={props.live}>
                  {/* One press: what is still unsaved goes as one ask.edit, then the yes (`onSend`). While the ask is being
                      answered in words instead, the filled button is that field's own Send, never this one beside it. */}
                  <Btn kind={heldOf(askId(), pid()).open ? "" : "pri"} icon="i-send" aria-busy={busy() === "send" ? "true" : undefined} disabled={busy() !== "" || !!fault() || stranded()} onClick={(e) => void onSend(e)}>
                    {sendLabel(x().channel)}
                  </Btn>
                  <Btn aria-busy={busy() === "no" ? "true" : undefined} disabled={busy() !== ""} onClick={(e) => void onNo(e)}>
                    {t("asks.w.notNow")}
                  </Btn>
                  {/* After the two answers, so the first edit never moves one of them under a press. */}
                  <Show when={dirty() || typing()}>
                    <button type="button" class="lk od-reset" disabled={busy() !== ""} onClick={reset}>
                      {t("asks.out.reset")}
                    </button>
                  </Show>
                </Show>
                {/* Open: edited (saved) before. Settled, Edited is said once, with the outcome in this place. */}
                <Show when={!answer() && !dirty() && (x().editedByMember || !!saved())}>
                  <Chip icon="i-edit">{t("asks.out.edited")}</Chip>
                </Show>
              </span>
              {props.trail}
            </div>
          </InFoot>
        </Show>
      </div>
    </section>
  );
}
