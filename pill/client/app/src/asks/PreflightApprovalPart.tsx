// A pre-flight approval (`PartSpec::PreflightApproval`, NI-P3): one action an integration takes outside Pill, read as
// facts before the member approves it: a document to sign (its Deliverable pinned, its signers in order), a payment or a
// journal (its lines, a debit and credit ledger, its totals, and a fault where they do not balance), a deploy or a pull
// request (its checks as chips), or any other change. One component for an ask's page in Inbox and for its card (a
// thread's, the phone's Inbox), open and settled alike, as `SpendApprovalPart.tsx` is.
//
// Its facts are a key-value ledger, its states chips, its lines a CSS grid (never a table, never subgrid: iOS WebKit
// draws voids under subgrid ledgers): no sentence for a state, no status dot, no mid-dot, no raw id. A pinned
// Deliverable opens in Pill's own Side Panel beside its thread while that thread is the screen, else Expanded under the
// ask's own project (Back returns to the ask): never a preview over the page. A ledger balances on its lines alone.
//
// `answerOnce` and `Facts` are shared with the outward draft and the secret lease parts.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Btn, Chip } from "../kit";
import { Ic, str } from "../ui";
import { go, phone, place } from "../route";
import { plainWords } from "../shell/refusals";
import { openBeside } from "../thread/besideStore";
import { answerFelt } from "./answerFelt";
import { expectRev } from "./expect";
import { refusedAsRewritten, release } from "./held";
import { ANSWER_EARLIER, REWRITTEN, isInactiveRefusal, isRewrittenRefusal } from "./refusal";
import { balanceFault, balanceOf, categoryWord, isLedger, mimeWord, money, pinnedRoute, preflightDone, readPreflight, signerWord } from "./preflightApproval";
import type { Fact, PinnedDeliverable } from "./preflightApproval";
import type { BeforeSend, EnsureActive } from "./AskCard";
import { prFactSaid, prIntent, prPinOf, prTargetSaid } from "./prPreflight";
import { hubFeaturesSaid, hubSupportsPrCardActions, prCardHidden } from "../deliverables/pullRequest/prFeature";
import { pinRowOf } from "../deliverables/pullRequest/prRows";
import { prSnapshotOf } from "../deliverables/pullRequest/prStore";
import { PrPinnedCard, PrPreflightActions } from "./PrPreflightActions";
import "../design/ni-p3-asks.css";

export { isPreflightPart } from "./preflightApproval";

/**
 * Answers one part with `value`, in one `ask.answer` of its own: "" once the hub took it, else why not, in a few words.
 * A part rewritten since it was read is marked so (`REWRITTEN`), and the next answer goes with the revision drawn now.
 */
export async function answerOnce(ask: string, part: string, value: Row, rev: { expect_rev?: number } = expectRev(ask, part)): Promise<string> {
  try {
    // Felt as it goes (`success`), and again if refused (`warning`): `answerFelt`.
    const a = await answerFelt(ask, part, value, rev);
    const reason = str((a as { reason?: unknown }).reason);
    if (a.ok) {
      release(ask, part);
      return "";
    }
    if (isRewrittenRefusal(reason)) {
      refusedAsRewritten(ask, part, REWRITTEN);
      return REWRITTEN;
    }
    if (isInactiveRefusal(reason)) return ANSWER_EARLIER;
    return plainWords(reason, "Not sent") || "Not sent";
  } catch {
    return "Not sent";
  }
}

/** A flat key-value ledger: one fixed label column, the value beside it; under 420px, the value under its label. */
export function Facts(props: { facts: Fact[]; label?: string }): JSX.Element {
  return (
    <Show when={props.facts.length}>
      <dl class="nip-kv" aria-label={props.label}>
        <For each={props.facts}>
          {(f) => (
            <div>
              <dt>{f.label}</dt>
              <dd class={f.tone === "normal" ? undefined : `nip-${f.tone}`}>{f.value}</dd>
            </div>
          )}
        </For>
      </dl>
    </Show>
  );
}

/**
 * Opens a pinned Deliverable from its ask (`pinnedRoute`): beside the ask's thread in the Side Panel while that thread
 * is the screen, else Expanded under the ask's own project, so Back returns to the ask.
 */
export function openPinned(d: PinnedDeliverable, ask: Row): void {
  const p = place();
  const r = pinnedRoute(
    { thread: str(ask.thread), screen: p.screen as { kind: string; id?: string }, phone: phone(), width: typeof innerWidth === "number" ? innerWidth : 1200, askProject: str(ask.project), placeProject: p.project ?? null },
    d,
  );
  if ("beside" in r) return void openBeside(r.beside, { target: { kind: "deliverable", id: d.deliverable }, rev: d.revision || null });
  go({ project: r.expanded.project, screen: { kind: "deliverable", id: r.expanded.id, ...(r.expanded.rev ? { rev: r.expanded.rev } : {}) } });
}

let drawn = 0;

export interface PreflightApprovalPartProps {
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

export function PreflightApprovalPart(props: PreflightApprovalPartProps): JSX.Element {
  const id = `pfa-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const x = createMemo(() => readPreflight(props.part.spec));
  // A pull request's (NI-W2): its live card in place of its pin's row, and its own actions (`PrPreflightActions.tsx`),
  // once a pinned deliverable's own row says it is a forge's pull request card. While a row is still read, neither
  // those actions nor the part's own Approve: a pin that is not one reads as every other pre-flight approval does.
  // On a hub that does not offer the card, never one: the pin keeps its row, the head line its target.
  const prRead = createMemo(() => (prCardHidden() ? null : prPinOf(x(), pinRowOf)));
  const prPin = () => {
    const r = prRead();
    return r === "wait" ? null : r;
  };
  /** Its own actions: on a hub that takes them. On one that does not, its card is read-only and the part's own buttons answer. */
  const prActs = () => !!prPin() && hubSupportsPrCardActions();
  // Until the hub says what it takes, none of the part's own either: its Approve (`Merge`) would only answer the ask.
  const prWait = () => prRead() === "wait" || (!!prPin() && !hubFeaturesSaid());
  const pinned = () => x().deliverables.filter((d) => d !== prPin());
  /** The pull request its card draws, once read: what it says itself is not said again over it. */
  const prShown = () => prSnapshotOf(prPin()?.deliverable);
  /** The head line names what the card does not: left out where the card names the same pull request. */
  const named = () => {
    const s = prShown();
    return !s || (!!x().target && !prTargetSaid(s, x().target));
  };
  const answer = () => props.part.answer as Row | undefined;
  const balance = createMemo(() => balanceOf(x()));
  const ledger = createMemo(() => isLedger(x()));
  const cur = () => x().totals?.currency ?? "";
  /** A line has an amount of its own (an invoice's), not a debit or a credit. */
  const amounts = createMemo(() => !ledger() && x().lineItems.some((l) => l.amount !== null));
  const quantities = createMemo(() => x().lineItems.some((l) => !!l.quantity));
  const taxes = createMemo(() => x().lineItems.some((l) => l.tax !== null));
  /** The ledger's columns, one fixed width each, so figures line up across its rows (each row its own grid). */
  const columns = createMemo(() => ["minmax(0, 1fr)", quantities() ? "56px" : "", taxes() ? "96px" : "", "112px", ledger() ? "112px" : ""].filter(Boolean).join(" "));

  const facts = createMemo((): Fact[] => {
    const p = x();
    const out: Fact[] = [];
    if (p.profile) out.push({ label: "Account", value: p.profile, tone: "normal" });
    const s = prShown();
    out.push(...(s ? p.facts.filter((f) => !prFactSaid(s, f)) : p.facts));
    if (p.undo) out.push({ label: "Undo", value: p.undo, tone: "normal" });
    return out;
  });

  const totals = createMemo((): Array<{ k: string; v: string; strong?: boolean }> => {
    const t = x().totals;
    if (!t) return [];
    const rows: Array<{ k: string; v: string; strong?: boolean }> = [];
    if (t.subtotal !== null) rows.push({ k: "Subtotal", v: money(t.subtotal, t.currency) });
    if (t.tax !== null) rows.push({ k: "Tax", v: money(t.tax, t.currency) });
    if (t.total !== null) rows.push({ k: "Total", v: money(t.total, t.currency), strong: true });
    return rows;
  });

  const [busy, setBusy] = createSignal<"" | "yes" | "no">("");
  const [why, setWhy] = createSignal("");
  const act = async (kind: "yes" | "no", e: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e)) return;
    setBusy(kind);
    setWhy("");
    const [ask, part] = [askId(), pid()];
    setWhy((await props.ensureActive?.({ kind })) || (await answerOnce(ask, part, { kind })));
    setBusy("");
  };
  /** A pull request's quiet Decline: the ask's own No, held as any press is. */
  const declinePr = async (e: Event): Promise<string> => {
    if (props.beforeSend && !props.beforeSend(e)) return "";
    const [ask, part] = [askId(), pid()];
    return (await props.ensureActive?.({ kind: "no" })) || answerOnce(ask, part, { kind: "no" });
  };
  /** A ledger that does not balance (or whose totals say other than its lines) is never approved here. */
  const blocked = () => !!balance() && !balance()!.balanced;
  const fault = () => balanceFault(balance(), cur());
  const done = () => preflightDone(props.part, x());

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
  const heading = () => (x().action ? `${x().action}?` : "Approve this action?");

  return (
    <section
      class={{ nip: true, "nip-pf": true, "nip-inl": !!props.inline, "u-on-panel": !!props.inline }}
      id={id}
      data-part={pid()}
      data-kind="preflight_approval"
      data-category={x().category}
      data-balanced={balance() ? String(balance()!.balanced) : undefined}
      aria-labelledby={props.heading ? `${id}-h` : undefined}
      aria-label={props.heading ? undefined : heading()}
    >
      <Show when={props.heading}>
        <H>{heading()}</H>
      </Show>
      <Show when={named()}>
        <div class="nip-who">
          <Ic i={x().category === "signature" ? "i-sign" : x().category === "finance" ? "i-card" : x().category === "deploy" ? "i-cloud" : x().category === "pull_request" ? "i-commit" : "i-edit"} class="ic s" />
          <strong class="nip-name">{x().target || x().action}</strong>
          <Chip>{categoryWord(x().category)}</Chip>
        </div>
      </Show>
      <Show when={x().chips.length}>
        <ul class="nip-chips" aria-label="Checks">
          <For each={x().chips}>
            {(c) => (
              <li class={`u-chip nip-chip nip-${c.tone}`}>
                <Show when={c.tone !== "quiet"}>
                  <Ic i={c.tone === "ok" ? "i-check" : "i-fault"} class="u-ic" />
                </Show>
                <span class="nip-chip-k">{c.label}</span>
                <Show when={c.value}>
                  <span class="nip-chip-v num">{c.value}</span>
                </Show>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <Facts facts={facts()} />
      <Show when={prPin()}>{(d) => <PrPinnedCard pin={d()} onOpen={() => openPinned(d(), props.ask)} />}</Show>
      <Show when={pinned().length}>
        <ul class="nip-files" aria-label="Deliverables">
          <For each={pinned()}>
            {(d) => (
              <li>
                <button type="button" class="nip-file" aria-label={`Open ${d.title || "Deliverable"}`} onClick={() => openPinned(d, props.ask)}>
                  <Ic i="i-doc" class="ic s" />
                  <span class="nip-file-n">{d.title || "Deliverable"}</span>
                  <Show when={mimeWord(d.mediaType)}>
                    <span class="nip-file-m">{mimeWord(d.mediaType)}</span>
                  </Show>
                  <Ic i="i-beside" class="ic s nip-file-go" />
                </button>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <Show when={x().signers.length}>
        <div class="nip-sec">
          <h5 class="nip-sec-h">Signing order</h5>
          {/* Who signs, in order, and where each envelope goes: the address is what is approved, read before the name. */}
          <ol class="nip-sign">
            <For each={x().signers}>
              {(sg, i) => {
                const st = () => signerWord(sg.status);
                return (
                  <li class="nip-signer">
                    <span class="nip-ord num" aria-hidden="true">
                      {sg.order ?? i() + 1}
                    </span>
                    <span class="nip-signer-w">
                      <span class="nip-signer-l">
                        <span class="nip-signer-n">{sg.name}</span>
                        <Show when={sg.role}>
                          <span class="nip-signer-r">{sg.role}</span>
                        </Show>
                      </span>
                      <Show when={sg.email}>
                        <span class="nip-signer-e">{sg.email}</span>
                      </Show>
                    </span>
                    <Show when={st().word}>
                      <Chip class={st().tone === "quiet" ? undefined : `nip-${st().tone}`}>{st().word}</Chip>
                    </Show>
                  </li>
                );
              }}
            </For>
          </ol>
        </div>
      </Show>
      <Show when={x().lineItems.length || totals().length || balance()}>
        <div class={{ "nip-led": true, "nip-led-dc": ledger() }} style={{ "--nip-c": columns() }} role="table" aria-label={ledger() ? "Debits and credits" : "Line items"}>
          <Show when={x().lineItems.length}>
            <div class="nip-led-r nip-led-hd" role="row">
              <span role="columnheader">{ledger() ? "Account" : "Item"}</span>
              <Show when={quantities()}>
                <span role="columnheader" class="num">
                  Qty
                </span>
              </Show>
              <Show when={taxes()}>
                <span role="columnheader" class="num">
                  Tax
                </span>
              </Show>
              <Show when={ledger()} fallback={<span role="columnheader" class="num">Amount</span>}>
                <span role="columnheader" class="num">
                  Debit
                </span>
                <span role="columnheader" class="num">
                  Credit
                </span>
              </Show>
            </div>
          </Show>
          <For each={x().lineItems}>
            {(l) => (
              <div class="nip-led-r" role="row">
                <span class="nip-led-d" role="cell">
                  <span>{l.description}</span>
                  <Show when={l.account}>
                    <span class="nip-led-a">{l.account}</span>
                  </Show>
                </span>
                <Show when={quantities()}>
                  <span class="num nip-led-n" role="cell" data-k="Qty">
                    {l.quantity}
                  </span>
                </Show>
                <Show when={taxes()}>
                  <span class="num nip-led-n" role="cell" data-k="Tax">
                    {money(l.tax, cur())}
                  </span>
                </Show>
                <Show when={ledger()} fallback={<span class="num nip-led-n" role="cell" data-k="Amount">{amounts() ? money(l.amount, cur()) : ""}</span>}>
                  <span class="num nip-led-n" role="cell" data-k="Debit">
                    {money(l.debit, cur())}
                  </span>
                  <span class="num nip-led-n" role="cell" data-k="Credit">
                    {money(l.credit, cur())}
                  </span>
                </Show>
              </div>
            )}
          </For>
          <Show when={balance()}>
            {(b) => (
              <div class="nip-led-r nip-led-t" role="row">
                <span class="nip-led-d" role="rowheader">
                  Totals
                </span>
                <Show when={quantities()}>
                  <span role="cell" />
                </Show>
                <Show when={taxes()}>
                  <span role="cell" />
                </Show>
                <span class="num nip-led-n" role="cell" data-k="Debit">
                  {money(b().debit, cur())}
                </span>
                <span class="num nip-led-n" role="cell" data-k="Credit">
                  {money(b().credit, cur())}
                </span>
              </div>
            )}
          </Show>
          <For each={totals()}>
            {(t) => (
              <div class={{ "nip-led-r": true, "nip-led-t": true, "nip-led-sum": !!t.strong }} role="row">
                <span class="nip-led-d" role="rowheader">
                  {t.k}
                </span>
                <span class="num nip-led-n nip-led-last" role="cell">
                  {t.v}
                </span>
              </div>
            )}
          </For>
        </div>
        <Show when={balance()}>
          {(b) => (
            <p class="nip-bal">
              <Show when={b().balanced} fallback={<Chip class="nip-fault" icon="i-fault">{fault()}</Chip>}>
                <Chip class="nip-ok" icon="i-check">
                  Balanced
                </Chip>
              </Show>
            </p>
          )}
        </Show>
      </Show>
      <Show
        when={!answer()}
        fallback={
          <p class="nip-done">
            <Ic i={done().no ? "i-minus" : "i-check"} class="ic s" />
            <Chip class={done().no ? undefined : "nip-ok"}>{done().word}</Chip>
            {/* Its outward action is kept: named, never shown by its id (which reads on hover alone). */}
            <Show when={x().outwardActionId}>
              <span class="u-chip nip-ok" title={x().outwardActionId}>
                <Ic i="i-check" class="u-ic" />
                Logged
              </span>
            </Show>
          </p>
        }
      >
        <Show
          when={!prActs()}
          fallback={<PrPreflightActions ask={props.ask} part={props.part} pin={prPin()!} intent={prIntent(x())} live={props.live} trail={props.trail} beforeSend={props.beforeSend} ensureActive={props.ensureActive} declineLabel={x().declineLabel} decline={declinePr} />}
        >
          <Show when={props.live || props.trail}>
            <div class="nip-acts">
              <Show when={props.live && !prWait()}>
                <Btn kind="pri" aria-busy={busy() === "yes" ? "true" : undefined} disabled={busy() !== "" || blocked()} onClick={(e) => void act("yes", e)}>
                  {x().approveLabel}
                </Btn>
                <Btn aria-busy={busy() === "no" ? "true" : undefined} disabled={busy() !== ""} onClick={(e) => void act("no", e)}>
                  {x().declineLabel}
                </Btn>
              </Show>
              {props.trail}
            </div>
          </Show>
        </Show>
        <Show when={why()}>
          <p class="nip-why" role="alert">
            {why()}
          </p>
        </Show>
      </Show>
    </section>
  );
}
