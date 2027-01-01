// A spend approved in Link (Stripe Link, waves/active #21325): a `spend` part the hub raised from an agent's spend
// request. The member approves it in the Link app, never with a yes here: "Approve in Link" opens the request's own
// page (https alone), "Check status" asks Link now (`integration.spend_check`), and "Deny" answers no. After a no that
// Link has not said it cancelled, the same command cancels it there again, so it is "Cancel again". The hub watches
// the request and settles the part itself once Link says approved, denied, expired or cancelled; the asking thread
// wakes then. A step-up Link asks for (`requires_action`) is drawn above the actions with its own button. One
// component for an ask's page in Inbox and for its card (a thread's, the phone's Inbox), open and settled alike, as
// `ComputerUsePart.tsx` is for computer use. Its facts are a key-value ledger and its state a chip: no sentence for a
// state, no status dot, no mid-dot.
//
// Here too, a purchase on a vault card while a Vault password is on (VP-2, `VaultSpendPart`): the same ledger, and the
// password in place of a plain yes, which the hub would refuse. One step approves it and unlocks the card for it.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Btn, Chip, Spin, toast } from "../kit";
import { Ic, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { spendCheck } from "../settings/integrations/api";
import { AskItem } from "../settings/vaultItem";
import { moneyWords } from "../secret-form/vaultWords";
import { VaultAnswer } from "./VaultUnlockPart";
import type { VaultUnlockPartProps } from "./VaultUnlockPart";
import { clean } from "./preflightApproval";
import { answerFelt, whyNot } from "./answerFelt";
import { askMoved } from "./askRow";
import { expectRev } from "./expect";
import { release } from "./held";
import { ANSWER_EARLIER, isInactiveRefusal } from "./refusal";
import type { BeforeSend, EnsureActive, OwnSent } from "./AskCard";
import { amountWords, answeredStatus, approvedInLink, countdown, heldYes, howOften, onItsWay, readSpendPart, settled, spendHeading, statusWord, uncancelled } from "./spendApproval";
import { HELD_WORD, actionWord, cancelledWord, checkedWord, heldWord, resumesChip, stepMessage } from "./spendStep";
import { useParked } from "../thread/parked";
import "../design/stripe-link.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";
import "../i18n/catalogs/en/inbox";

export { isLinkSpendPart, spendHeading } from "./spendApproval";

let drawn = 0;

export interface SpendApprovalPartProps {
  ask: Row;
  part: Row;
  /** Inside a card (a thread's, the Inbox's): its own row's way out (Open thread, Dismiss) beside the actions. */
  inline?: boolean;
  /** The part's heading level; false when the page draws it already. */
  heading?: "h3" | "h4" | false;
  /** Answerable here now: the member's, open, nothing settling. Not: its facts alone. */
  live: boolean;
  /** The member's own, answered or not: one they said no to, that Link did not cancel, may still be looked at in Link and
   *  checked. Not: its facts alone. */
  checks?: boolean;
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending. */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, answered first where they are not yet (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
  /** Told as its answer goes (`OwnSent`). */
  onSent?: OwnSent;
}

export function SpendApprovalPart(props: SpendApprovalPartProps): JSX.Element {
  const id = `spa-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const x = createMemo(() => readSpendPart(props.part));
  const answer = () => props.part.answer as Row | undefined;
  /** Where the record has this request, for a check to be held against. */
  const stands = createMemo(() => {
    const spec = (props.part.spec ?? {}) as Row;
    return JSON.stringify([askId(), pid(), x().requestId, x().status, spec.next_action ?? null]);
  });
  /** What a check said last, until the row itself moves on (`of`: as it stood when that was asked), and whether that settled
   *  the ask (`done`): an ending it did not take leaves it waiting on the member. */
  const [checked, setChecked] = createSignal<{ said: string; of: string; done: boolean } | null>(null);
  const status = () => {
    if (answer()) return answeredStatus(props.part, x());
    const last = checked();
    return last && last.of === stands() && !settled(x().status) ? last.said : x().status;
  };
  /** Approved in Link and held here: its page is only looked at, and no clock runs on it. */
  const held = () => !answer() && heldYes({ status: status(), next: x().next });
  /** Let through, its end still to come: no clock runs on it either, its page is only there to look at, and Link takes no
   *  cancel of it, so there is no Deny. */
  const paying = () => !answer() && onItsWay(status());
  /** A check heard it end before the row did: nothing is left to approve or deny, only to check again. */
  const ended = () => {
    const last = checked();
    return !answer() && !!last && last.done && last.of === stands() && settled(last.said);
  };
  const word = () => (held() ? { word: HELD_WORD(), fault: false } : statusWord(status()));
  /** The step above the actions: one Link waits on, or why its yes is held. After a no it says that Link did not cancel the
   *  request, or has not said, till the hub hears that it did: the payment may still go through. */
  const step = () => ((answer() ? uncancelled(x()) : !settled(status())) ? x().next : null);

  // The clock: once a second, only while it is open, unsettled and has an end.
  // Written in the effect below as it starts ticking (as `AskCard`'s clock is), so its first second is never stale.
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  const parked = useParked();
  const ticking = createMemo(() => !parked() && !answer() && !settled(status()) && !held() && !paying() && x().expiresAt !== null);
  createEffect(ticking, (on) => {
    if (!on) return;
    setNow(Date.now());
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  });
  const left = () => (answer() || settled(status()) || held() || paying() ? "" : countdown(x().expiresAt, now()));
  /** A step-up Link waits on, with its page: verification is then the one primary action. */
  const verifying = createMemo(() => (!answer() && status() === "requires_action" && x().next?.url ? x().next : null));
  /** Approve in Link beside it only where it opens a page of its own; then never the primary. */
  const approveUrl = () => {
    const url = x().approvalUrl;
    const v = verifying();
    return v && url === v.url ? null : url;
  };

  const [busy, setBusy] = createSignal<"" | "check" | "deny">("");
  const [why, setWhy] = createSignal("");

  const check = async () => {
    if (busy()) return;
    setBusy("check");
    setWhy("");
    const [ask, part, of] = [askId(), pid(), stands()];
    const a = await spendCheck({ ask, request: x().requestId || undefined });
    // Another's by now: this says nothing of that one.
    if (askId() !== ask || pid() !== part) return void setBusy("");
    if (!a.ok) {
      setBusy("");
      // After a no it was a cancel that did not go out, as a Deny that did not.
      const failed = answer() ? t("asks.notSent") : t("asks.link.notChecked");
      return void setWhy(plainWords(a.reason, failed) || failed);
    }
    const said = str(a.output.approval_status).toLowerCase();
    const done = a.output.settled !== false;
    if (said) setChecked({ said, of, done });
    // Answered, the ask is read from the hub's record, which an older hub never says has moved.
    const heard = answer() ? askMoved(ask) : null;
    // One still not known to be cancelled is said to be just that: Link may not have been reached at all. The answer says the
    // same of one Link is now known to have let through, so which it is is read from the ask, as the check left it.
    const next = heard && !done ? await nextHeard(heard, part) : null;
    setBusy("");
    const word = !heard ? checkedWord(said, done) : cancelledWord(said, done, next);
    // A cancel not known to have worked is no success: the tick is for one that is over.
    toast({ text: word, icon: next ? "i-warn" : undefined });
  };

  /** What is left of a denied spend as the hub's record has it now (`heard`). Where that could not be read, as the card shows
   *  it by then: it may have been told meanwhile, and what it showed before the check is no word of now. */
  const nextHeard = async (heard: Promise<Row | null>, part: string) => {
    const parts = ((await heard)?.parts as Row[] | undefined) ?? [];
    const now = parts.find((p) => str(p.id) === part);
    return now ? readSpendPart(now).next : x().next;
  };

  /** Deny: the one answer given here, in one `ask.answer` of its own. */
  const deny = async (e: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e, { kind: "no" })) return;
    setBusy("deny");
    setWhy("");
    const [ask, part] = [askId(), pid()];
    try {
      const first = await props.ensureActive?.({ kind: "no" });
      if (first) return void setWhy(first);
      const going = answerFelt(ask, part, { kind: "no" }, expectRev(ask, part));
      props.onSent?.({ kind: "no" }, whyNot(going));
      const a = await going;
      if (a.ok) release(ask, part);
      else if (isInactiveRefusal(str((a as { reason?: unknown }).reason))) setWhy(ANSWER_EARLIER());
      else setWhy(plainWords(str((a as { reason?: unknown }).reason), t("asks.notSent")));
    } catch {
      setWhy(t("asks.notSent"));
    } finally {
      setBusy("");
    }
  };

  const open = (url: string | null) => {
    if (!url) return;
    try {
      window.open(url, "_blank", "noopener,noreferrer");
    } catch {
      setWhy(t("asks.link.notOpened"));
    }
  };

  /** Answered no, and Link not known to have cancelled it: what is left is to look at it there, and to check again. Never
   *  another answer. */
  const unsettled = () => !!answer() && !!props.checks && uncancelled(x());
  /** Asks Link where it stands; after a no, cancels it there again, and says so. As wide while it does, the spinner over its
   *  words' own place, so nothing beside it moves under a pointer. */
  const CheckStatus = () => (
    <Btn aria-busy={busy() === "check" ? "true" : undefined} disabled={busy() !== ""} onClick={() => void check()}>
      <span class="spa-check">
        <span class={{ "spa-check-w": true, going: busy() === "check" }}>{answer() ? t("asks.link.cancelAgain") : t("asks.link.check")}</span>
        <Show when={busy() === "check"}>
          <Spin label={answer() ? t("asks.link.cancelling") : t("asks.link.checking")} />
        </Show>
      </span>
    </Btn>
  );

  // Its request's id is Link's own, for no person: kept on the section (`data-request-id`), never a row.
  const facts = createMemo((): Array<[string, string]> =>
    (
      [
        [t("asks.link.merchant"), x().vendor],
        [t("asks.ques.for"), x().item],
        [t("asks.con.account"), x().profile],
        [t("asks.ques.card"), x().method],
        [t("asks.link.often"), howOften(x().howOften)],
      ] as Array<[string, string]>
    ).filter(([, v]) => !!v),
  );

  const H = (p: { children: JSX.Element }) =>
    props.heading === "h3" ? (
      <h3 class="spa-h" id={`${id}-h`}>
        {p.children}
      </h3>
    ) : (
      <h4 class="spa-h" id={`${id}-h`}>
        {p.children}
      </h4>
    );

  return (
    <section class={{ spa: true, "spa-inl": !!props.inline, "u-on-panel": !!props.inline }} id={id} data-part={pid()} data-kind="spend" data-status={status() || undefined} data-request-id={x().requestId || undefined} aria-labelledby={props.heading ? `${id}-h` : undefined} aria-label={props.heading ? undefined : spendHeading(props.part, props.ask.state)}>
      <Show when={props.heading}>
        <H>{spendHeading(props.part, props.ask.state)}</H>
      </Show>
      <div class="spa-amount">
        <strong class="num">{amountWords(x().amount, x().currency)}</strong>
        {/* Quiet beside a step that has a fault of its own: the member's no is no fault, that it was not cancelled is. */}
        <Chip class={word().fault && !step() ? "slink-fault" : undefined}>{word().word}</Chip>
        <Show when={left()}>
          <Chip class={left() === t("inbox.expired") ? "slink-fault" : undefined}>
            <Ic i="i-clock" class="u-ic" />
            <span class="num">{left() === t("inbox.expired") ? left() : t("asks.link.expires", { time: left() })}</span>
          </Chip>
        </Show>
      </div>
      <dl class="spa-kv">
        <For each={facts()}>
          {([k, v]) => (
            <div>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          )}
        </For>
      </dl>
      <Show when={step()}>
        {(n) => (
          <div class="spa-step" role="group" aria-label={uncancelled(x()) ? HELD_WORD() : t("asks.link.verification")}>
            <div class="spa-step-h">
              <Ic i={uncancelled(x()) ? "i-warn" : "i-shield"} class="ic s" />
              <Show
                when={uncancelled(x())}
                fallback={
                  <>
                    <Chip>{actionWord(n().kind)}</Chip>
                    <Chip>{resumesChip(n())}</Chip>
                  </>
                }
              >
                <Show when={approvedInLink(x())}>
                  <Chip>{t("asks.link.approvedIn")}</Chip>
                </Show>
                <Chip class={n().unconfirmed || n().kind === "not_cancelled" ? "slink-fault" : undefined}>{heldWord(n())}</Chip>
              </Show>
            </div>
            <Show when={stepMessage(n())}>{(said) => <p class="spa-step-m">{said()}</p>}</Show>
            <Show when={props.live && n().url}>
              <div class="spa-acts">
                <Btn kind={verifying() ? "pri" : undefined} icon="i-open" onClick={() => open(n().url)}>
                  {t("asks.link.verify")}
                </Btn>
              </div>
            </Show>
          </div>
        )}
      </Show>
      <Show
        when={!answer()}
        fallback={
          <Show when={unsettled()}>
            <div class="spa-acts">
              <Show when={approvedInLink(x()) && x().approvalUrl}>
                <Btn kind="pri" icon="i-open" onClick={() => open(x().approvalUrl)}>
                  {t("asks.link.open")}
                </Btn>
              </Show>
              {/* The one button in both, so it keeps the focus when what Link did is heard. */}
              <CheckStatus />
            </div>
          </Show>
        }
      >
        <Show when={props.live || props.trail}>
          <div class="spa-acts">
            <Show when={props.live}>
              <Show when={!ended() && approveUrl()}>
                <Btn kind={verifying() || paying() ? undefined : "pri"} icon="i-open" onClick={() => open(approveUrl())}>
                  {held() || paying() ? t("asks.link.open") : t("asks.link.approve")}
                </Btn>
              </Show>
              <CheckStatus />
              <Show when={(!paying() && !ended()) || busy() === "deny"}>
                <Btn aria-busy={busy() === "deny" ? "true" : undefined} disabled={busy() !== ""} onClick={(e) => void deny(e)}>
                  {t("asks.w.deny")}
                </Btn>
              </Show>
            </Show>
            {props.trail}
          </div>
        </Show>
      </Show>
      <Show when={why()}>
        <p class="spa-why" role="alert">
          {why()}
        </p>
      </Show>
    </section>
  );
}

/** A purchase on a vault card, approved with the Vault password (`isLockedSpendPart`): open alone; answered, it reads as any spend does. */
export function VaultSpendPart(props: VaultUnlockPartProps): JSX.Element {
  const x = () => (props.part.spec ?? {}) as Row;
  const facts = createMemo((): Array<[string, string]> =>
    (
      [
        [t("asks.link.merchant"), clean(x().vendor, 160)],
        [t("asks.ques.for"), clean(x().item, 240)],
        [t("asks.link.often"), howOften(str(x().how_often))],
      ] as Array<[string, string]>
    ).filter(([, v]) => !!v),
  );
  return (
    <section class={{ spa: true, "spa-inl": !!props.inline, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }} data-part={str(props.part.id)} data-kind="spend" data-vault-card="" aria-label={t("asks.link.approveThis")}>
      <div class="spa-amount">
        <strong class="num">{moneyWords(x().amount, x().currency)}</strong>
      </div>
      <dl class="spa-kv">
        <For each={facts()}>
          {([k, v]) => (
            <div>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          )}
        </For>
        <div class="vt-spend-r">
          <dt>{t("asks.ques.card")}</dt>
          <dd>
            <AskItem name={str(x().card)} kind="card" />
          </dd>
        </div>
      </dl>
      <VaultAnswer ask={props.ask} part={props.part} yes={t("asks.link.unlock")} live={props.live} trail={props.trail} beforeSend={props.beforeSend} ensureActive={props.ensureActive} onSent={props.onSent} />
    </section>
  );
}
