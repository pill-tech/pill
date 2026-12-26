// A spend approved in Link (Stripe Link, waves/active #21325): a `spend` part the hub raised from an agent's spend
// request. The member approves it in the Link app, never with a yes here: "Approve in Link" opens the request's own
// page (https alone), "Check status" asks Link now (`integration.spend_check`), and "Deny" answers no. The hub watches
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
import { SpendCardBadge } from "../settings/vaultParts";
import { moneyWords } from "../secret-form/vaultWords";
import { VaultAnswer } from "./VaultUnlockPart";
import type { VaultUnlockPartProps } from "./VaultUnlockPart";
import { clean } from "./preflightApproval";
import { answerFelt } from "./answerFelt";
import { expectRev } from "./expect";
import { release } from "./held";
import { ANSWER_EARLIER, isInactiveRefusal } from "./refusal";
import type { BeforeSend, EnsureActive } from "./AskCard";
import { actionWord, amountWords, answeredStatus, countdown, howOften, readLinkSpend, resumesChip, settled, statusWord } from "./spendApproval";
import "../design/stripe-link.css";

export { isLinkSpendPart } from "./spendApproval";

/** The heading of a spend approved in Link, wherever it is drawn. */
export const SPEND_PART_HEADING = "Approve this spend in Link";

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
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending. */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, answered first where they are not yet (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
}

export function SpendApprovalPart(props: SpendApprovalPartProps): JSX.Element {
  const id = `spa-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const x = createMemo(() => readLinkSpend(props.part.spec));
  const answer = () => props.part.answer as Row | undefined;
  /** What a check said last, until the row itself moves on. */
  const [checked, setChecked] = createSignal("");
  const status = () => (answer() ? answeredStatus(props.part, x()) : checked() && !settled(x().status) ? checked() : x().status);
  const word = () => statusWord(status());

  // The clock: once a second, only while it is open, unsettled and has an end.
  // Written in the effect below as it starts ticking (as `AskCard`'s clock is), so its first second is never stale.
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  const ticking = createMemo(() => !answer() && !settled(status()) && x().expiresAt !== null);
  createEffect(ticking, (on) => {
    if (!on) return;
    setNow(Date.now());
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  });
  const left = () => (answer() || settled(status()) ? "" : countdown(x().expiresAt, now()));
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
    const a = await spendCheck({ ask: askId(), request: x().requestId || undefined });
    setBusy("");
    if (!a.ok) return void setWhy(plainWords(a.reason, "Not checked") || "Not checked");
    const st = str(a.output.approval_status).toLowerCase();
    if (st) setChecked(st);
    toast(st ? statusWord(st).word : "Checked");
  };

  /** Deny: the one answer given here, in one `ask.answer` of its own. */
  const deny = async (e: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e)) return;
    setBusy("deny");
    setWhy("");
    const [ask, part] = [askId(), pid()];
    try {
      const first = await props.ensureActive?.({ kind: "no" });
      if (first) return void setWhy(first);
      const a = await answerFelt(ask, part, { kind: "no" }, expectRev(ask, part));
      if (a.ok) release(ask, part);
      else if (isInactiveRefusal(str((a as { reason?: unknown }).reason))) setWhy(ANSWER_EARLIER);
      else setWhy(plainWords(str((a as { reason?: unknown }).reason), "Not sent"));
    } catch {
      setWhy("Not sent");
    } finally {
      setBusy("");
    }
  };

  const open = (url: string | null) => {
    if (!url) return;
    try {
      window.open(url, "_blank", "noopener,noreferrer");
    } catch {
      setWhy("Not opened");
    }
  };

  // Its request's id is Link's own, for no person: kept on the section (`data-request-id`), never a row.
  const facts = createMemo((): Array<[string, string]> =>
    (
      [
        ["Merchant", x().vendor],
        ["For", x().item],
        ["Account", x().profile],
        ["Card", x().method],
        ["Frequency", howOften(x().howOften)],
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
    <section class={{ spa: true, "spa-inl": !!props.inline }} id={id} data-part={pid()} data-kind="spend" data-status={status() || undefined} data-request-id={x().requestId || undefined} aria-labelledby={props.heading ? `${id}-h` : undefined} aria-label={props.heading ? undefined : SPEND_PART_HEADING}>
      <Show when={props.heading}>
        <H>{SPEND_PART_HEADING}</H>
      </Show>
      <div class="spa-amount">
        <strong class="num">{amountWords(x().amount, x().currency)}</strong>
        <Chip class={word().fault ? "slink-fault" : undefined}>{word().word}</Chip>
        <Show when={left()}>
          <Chip class={left() === "Expired" ? "slink-fault" : undefined}>
            <Ic i="i-clock" class="u-ic" />
            <span class="num">{left() === "Expired" ? "Expired" : `Expires ${left()}`}</span>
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
      <Show when={!answer() && !settled(status()) && x().next}>
        {(n) => (
          <div class="spa-step" role="group" aria-label="Verification">
            <div class="spa-step-h">
              <Ic i="i-shield" class="ic s" />
              <Chip>{actionWord(n().kind)}</Chip>
              <Chip>{resumesChip(n())}</Chip>
            </div>
            <Show when={n().message}>
              <p class="spa-step-m">{n().message}</p>
            </Show>
            <Show when={props.live && n().url}>
              <div class="spa-acts">
                <Btn kind={verifying() ? "pri" : undefined} icon="i-open" onClick={() => open(n().url)}>
                  Complete verification in Link
                </Btn>
              </div>
            </Show>
          </div>
        )}
      </Show>
      <Show
        when={!answer()}
        fallback={
          <p class="spa-done">
            <Ic i={word().fault || str((answer()?.value as Row | undefined)?.kind) === "no" ? "i-minus" : "i-check"} class="ic s" />
            <Chip class={word().fault ? "slink-fault" : undefined}>{word().word}</Chip>
          </p>
        }
      >
        <Show when={props.live || props.trail}>
          <div class="spa-acts">
            <Show when={props.live}>
              <Show when={approveUrl()}>
                <Btn kind={verifying() ? undefined : "pri"} icon="i-open" onClick={() => open(approveUrl())}>
                  Approve in Link
                </Btn>
              </Show>
              <Btn aria-busy={busy() === "check" ? "true" : undefined} disabled={busy() !== ""} onClick={() => void check()}>
                <Show when={busy() === "check"} fallback="Check status">
                  <Spin label="Checking" />
                </Show>
              </Btn>
              <Btn aria-busy={busy() === "deny" ? "true" : undefined} disabled={busy() !== ""} onClick={(e) => void deny(e)}>
                Deny
              </Btn>
            </Show>
            {props.trail}
          </div>
        </Show>
        <Show when={why()}>
          <p class="spa-why" role="alert">
            {why()}
          </p>
        </Show>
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
        ["Merchant", clean(x().vendor, 160)],
        ["For", clean(x().item, 240)],
        ["Frequency", howOften(str(x().how_often))],
      ] as Array<[string, string]>
    ).filter(([, v]) => !!v),
  );
  return (
    <section class={{ spa: true, "spa-inl": !!props.inline, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }} data-part={str(props.part.id)} data-kind="spend" data-vault-card="" aria-label="Approve this spend">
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
        <div>
          <dt>Card</dt>
          <dd>
            <SpendCardBadge name={str(x().card)} />
          </dd>
        </div>
      </dl>
      <VaultAnswer ask={props.ask} part={props.part} yes="Unlock & Approve" live={props.live} trail={props.trail} beforeSend={props.beforeSend} ensureActive={props.ensureActive} />
    </section>
  );
}
