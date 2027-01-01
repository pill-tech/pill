// An outward draft's card from before NI-W5 (NI-P3), drawn where the hub does not say `feat:outward_email_cal_drafts`
// (`outwardDraftOffered.ts`): there the hub sends nothing itself, so the yes is the asking thread's to act on, and the
// card says Approved, never Sent. The component as it stood, moved here; goes once every hub offers the new one
// (`OutwardDraftPart.tsx`, whose props these are).
//
// An edit is measured from where it began (its `base`: the revision then, and the attachments then): it is sent with
// that revision, and a list of attachments that moved under it refuses its removals (`Draft changed`) rather than taking
// off whatever now sits in a place. Saved, the edit stays drawn (fields held) until the part itself reads it, so nothing
// typed in the meantime is built on the draft from before. Settled, the part draws what the hub holds, never an edit.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { isImeComposing } from "../kit/ime";
import { send } from "../sync";
import { Btn, Chip } from "../kit";
import { Ic, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { hapticNotify } from "../platform/haptics";
import { expectRev } from "./expect";
import { refusedAsRewritten } from "./held";
import { REWRITTEN, isRewrittenRefusal } from "./refusal";
import { answeredRev, attachmentsKey, channelWord, draftHeading, editDirty, editOf, readOutwardDraft, saveStep, sendLabel, sizeWords } from "./outwardDraft";
import { addRecipients, draftDone, editFault, withTyped } from "./outwardDraftLegacy";
import type { DraftEdit } from "./outwardDraft";
import { mimeWord } from "./preflightApproval";
import type { Fact } from "./preflightApproval";
import { Facts, answerOnce, openPinned } from "./PreflightApprovalPart";
import type { OutwardDraftPartProps } from "./OutwardDraftPart";
import "../design/ni-p3-asks.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

let drawn = 0;

/** How long a saved edit is held while the part catches up, at most: past it the part's own draft is drawn again. */
const SAVED_HOLD_MS = 10_000;

/** Said when edits begun can no longer be saved: the ask was answered under them. Nothing goes until they are dropped. */
const EDITS_LATE = (): string => t("asks.out.cantSaveOld");

/** A change to one list of recipients, applied to the list as written so far (`change`). */
type ListChange = (was: string[]) => string[];

/**
 * One list of recipients, edited: each a chip with its own Remove, and a field that adds what is typed into it (at a
 * comma, Enter or leaving it; Send and Save take in what is still typed). `typed` is held by the part, so it can.
 */
function Recipients(props: { id: string; label: string; list: string[]; edit: boolean; held: boolean; typed: string; onTyped: (v: string) => void; onChange: (next: ListChange) => void }): JSX.Element {
  const commit = () => {
    const t = props.typed;
    if (!t.trim()) return;
    props.onChange((was) => addRecipients(was, t));
    props.onTyped("");
  };
  return (
    <div class="nip-f">
      <label class="nip-f-k" for={props.edit ? `${props.id}-in` : undefined} id={`${props.id}-k`}>
        {props.label}
      </label>
      <div class="nip-f-v">
        <ul class="nip-to" aria-labelledby={`${props.id}-k`}>
          <For each={props.list}>
            {(r) => (
              <li class="u-chip nip-to-r">
                <span class="nip-to-n">{r}</span>
                <Show when={props.edit}>
                  <button type="button" class="nip-x" data-tip={t("asks.removeTip")} aria-label={t("asks.removeWhat", { name: r })} disabled={props.held} onClick={() => props.onChange((was) => was.filter((x) => x !== r))}>
                    <Ic i="i-x" class="u-ic" />
                  </button>
                </Show>
              </li>
            )}
          </For>
          <Show when={props.edit}>
            <li class="nip-to-add">
              <input
                id={`${props.id}-in`}
                class="u-input nip-in"
                type="email"
                inputmode="email"
                autocomplete="off"
                autocorrect="off"
                spellcheck="false"
                aria-label={t("asks.out.addTo", { field: props.label })}
                placeholder={props.list.length ? t("asks.add") : t("asks.out.addRecipient")}
                disabled={props.held}
                value={props.typed}
                onInput={(e) => {
                  const v = e.currentTarget.value;
                  // A comma or a semicolon typed, or a list pasted: what is before it is a recipient.
                  if (/[,;\n]/.test(v)) {
                    props.onChange((was) => addRecipients(was, v));
                    props.onTyped("");
                    e.currentTarget.value = "";
                  } else props.onTyped(v);
                }}
                onKeyDown={(e) => {
                  if (isImeComposing(e)) return;
                  if (e.key === "Enter") {
                    e.preventDefault();
                    commit();
                  } else if (e.key === "Backspace" && !props.typed && props.list.length) props.onChange((was) => was.slice(0, -1));
                }}
                onBlur={commit}
              />
            </li>
          </Show>
        </ul>
      </div>
    </div>
  );
}

export function OutwardDraftPartLegacy(props: OutwardDraftPartProps): JSX.Element {
  const id = `odl-${++drawn}`;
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

  const [busy, setBusy] = createSignal<"" | "save" | "send" | "no">("");
  const [why, setWhy] = createSignal("");
  const fault = () => (editing() ? editFault(withTyped(now(), { to: typedTo(), cc: typedCc() })) : "");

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

  const onSave = async () => {
    if (busy()) return;
    const e = takeTyped();
    const f = editFault(e);
    if (f) return void setWhy(f);
    setBusy("save");
    setWhy("");
    setWhy((await save(e)).why);
    setBusy("");
  };

  const onSend = async (ev: Event) => {
    if (busy()) return;
    if (stranded()) return;
    const e = takeTyped();
    const f = editFault(e);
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

  const done = () => draftDone(props.part);
  const fromFacts = createMemo((): Fact[] => (x().fromLabel || x().profile ? [{ label: t("asks.out.from"), value: x().fromLabel || x().profile, tone: "normal" }] : []));
  const removed = (i: number) => now().removed.includes(i);
  const shownCount = () => x().attachments.filter((a) => !removed(a.index)).length;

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

  return (
    <section
      class={{ nip: true, "nip-odl": true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }}
      id={id}
      data-part={pid()}
      data-kind="outward_draft"
      data-channel={x().channel}
      data-dirty={dirty() ? "" : undefined}
      data-unsaved={!answer() && !busy() && (dirty() || !!typedTo().trim() || !!typedCc().trim()) ? "" : undefined}
      aria-labelledby={props.heading ? `${id}-h` : undefined}
      aria-label={props.heading ? undefined : draftHeading(x().channel)}
    >
      <Show when={props.heading}>
        <H>{draftHeading(x().channel)}</H>
      </Show>
      <div class="nip-who">
        <Ic i={x().channel === "calendar_invite" ? "i-cal" : x().channel === "message" ? "i-bubble" : "i-mail"} class="ic s" />
        <Chip>{channelWord(x().channel)}</Chip>
        {/* Open: unsaved edits, or edited (saved). Settled, Edited is said once, with the outcome below. */}
        <Show when={editing() && dirty()}>
          <Chip class="nip-emphasis">{t("asks.out.unsaved")}</Chip>
        </Show>
        <Show when={!answer() && !dirty() && (x().editedByMember || !!saved())}>
          <Chip icon="i-edit">{t("asks.out.edited")}</Chip>
        </Show>
      </div>
      <Facts facts={fromFacts()} />
      <div class="nip-form">
        <Recipients id={`${id}-to`} label={t("asks.out.to")} list={now().to} edit={editing()} held={holding()} typed={typedTo()} onTyped={setTypedTo} onChange={(to) => change((was) => ({ to: to(was.to) }))} />
        <Show when={editing() || now().cc.length}>
          <Recipients id={`${id}-cc`} label={t("asks.out.cc")} list={now().cc} edit={editing()} held={holding()} typed={typedCc()} onTyped={setTypedCc} onChange={(cc) => change((was) => ({ cc: cc(was.cc) }))} />
        </Show>
        <div class="nip-f">
          <label class="nip-f-k" for={editing() ? `${id}-sub` : undefined}>
            {t("asks.out.subject")}
          </label>
          <div class="nip-f-v">
            <Show when={editing()} fallback={<strong class="nip-sub">{now().subject}</strong>}>
              <input id={`${id}-sub`} class="u-input nip-in nip-in-w" type="text" maxlength={300} disabled={holding()} value={now().subject} onInput={(e) => change({ subject: e.currentTarget.value })} />
            </Show>
          </div>
        </div>
      </div>
      <Show when={x().eventMeta.length}>
        <Facts facts={x().eventMeta} label={t("asks.out.schedule")} />
      </Show>
      <div class="nip-body">
        <Show when={editing()} fallback={<p class="nip-body-t">{now().body}</p>}>
          <textarea id={`${id}-body`} class="u-input nip-ta" aria-label={t("asks.out.message")} rows={8} disabled={holding()} value={now().body} onInput={(e) => change({ body: e.currentTarget.value })} />
        </Show>
      </div>
      <Show when={shownCount()}>
        <ul class="nip-files" aria-label={t("asks.out.attachments")}>
          {/* Over the part's own list (one object each, kept while the part is the same), so taking one off keeps the
              others, and the focus, where they are. */}
          <For each={x().attachments}>
            {(a) => (
              <Show when={!removed(a.index)}>
                <li class="nip-att">
                  <Show
                    when={a.deliverable}
                    fallback={
                      <span class="nip-file nip-file-s">
                        <Ic i="i-clip" class="ic s" />
                        <span class="nip-file-n">{a.name}</span>
                        <Show when={a.size !== null}>
                          <span class="nip-file-m num">{sizeWords(a.size)}</span>
                        </Show>
                      </span>
                    }
                  >
                    <button type="button" class="nip-file" aria-label={t("asks.openWhat", { name: a.name })} onClick={() => openPinned({ deliverable: a.deliverable, title: a.name, revision: "", mediaType: a.mediaType }, props.ask)}>
                      <Ic i="i-doc" class="ic s" />
                      <span class="nip-file-n">{a.name}</span>
                      <Show when={a.size !== null} fallback={<Show when={mimeWord(a.mediaType)}>{(m) => <span class="nip-file-m">{m()}</span>}</Show>}>
                        <span class="nip-file-m num">{sizeWords(a.size)}</span>
                      </Show>
                    </button>
                  </Show>
                  <Show when={editing()}>
                    <button type="button" class="nip-x" data-tip={t("asks.removeTip")} aria-label={t("asks.removeWhat", { name: a.name })} disabled={holding()} onClick={() => change((was) => ({ removed: [...was.removed, a.index] }))}>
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
          <p class="nip-done">
            <Ic i={done().no ? "i-minus" : "i-check"} class="ic s" />
            <Chip class={done().no ? undefined : "nip-ok"}>{done().word}</Chip>
            <Show when={x().editedByMember}>
              <Chip icon="i-edit">{t("asks.out.edited")}</Chip>
            </Show>
            {/* Its outward action is kept: named, never shown by its id (which reads on hover alone). */}
            <Show when={x().outwardActionId}>
              <span class="u-chip nip-ok" title={x().outwardActionId}>
                <Ic i="i-check" class="u-ic" />
                {t("asks.out.logged")}
              </span>
            </Show>
          </p>
        }
      >
        <Show when={editing() && fault() && (dirty() || !!typedTo().trim() || !!typedCc().trim())}>
          <p class="nip-why">{fault()}</p>
        </Show>
        <Show when={props.live || props.trail}>
          <div class="nip-acts">
            <Show when={props.live}>
              <Btn kind="pri" icon="i-send" aria-busy={busy() === "send" ? "true" : undefined} disabled={busy() !== "" || !!fault() || stranded()} onClick={(e) => void onSend(e)}>
                {sendLabel(x().channel)}
              </Btn>
              <Show when={dirty() || !!typedTo().trim() || !!typedCc().trim()}>
                <Show when={canEdit() && props.canSaveEdits !== false}>
                  <Btn aria-busy={busy() === "save" ? "true" : undefined} disabled={busy() !== "" || !!fault()} onClick={() => void onSave()}>
                    {t("asks.out.save")}
                  </Btn>
                </Show>
                <Btn kind="quiet" disabled={busy() !== ""} onClick={forget}>
                  {t("asks.out.discard")}
                </Btn>
              </Show>
              <Btn aria-busy={busy() === "no" ? "true" : undefined} disabled={busy() !== ""} onClick={(e) => void onNo(e)}>
                {t("asks.w.notNow")}
              </Btn>
            </Show>
            {props.trail}
          </div>
        </Show>
        <Show when={stranded() ? EDITS_LATE() : why()}>
          <p class="nip-why" role="alert">
            {stranded() ? EDITS_LATE() : why()}
          </p>
        </Show>
      </Show>
    </section>
  );
}
