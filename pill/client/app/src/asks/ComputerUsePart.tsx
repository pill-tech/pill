// The computer use part of an ask (`PartSpec::ComputerUse`; CUA Slice 6B): an agent asks the member to turn computer
// use on, or to grant the OS permissions it needs, on a machine. The member sets it up right here, with the machine's
// own state and actions (`cua/CuaAccessPanel.tsx`, the same panel as the thread's recovery card), and the record
// answers the part yes by itself once that machine reports it ready (`computer_use_ready`). The one answer the member
// gives here is Not now. One component for the ask's own page in Inbox and for its card (in a thread, and wherever the
// card is drawn), open and answered alike, as `SecretPart.tsx` is for a secret.

import { Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useRow } from "../sync";
import { Ic, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { useThisComputer } from "../thread/thisComputer";
import { CuaAccessPanel } from "../cua/CuaAccessPanel";
import { CUA_ACT, askedExtra, cuaAnswerLine } from "../cua/access";
import { answerFelt, whyNot } from "./answerFelt";
import { expectRev } from "./expect";
import { refusedAsRewritten, release } from "./held";
import { ANSWER_EARLIER, REWRITTEN, isInactiveRefusal, isRewrittenRefusal } from "./refusal";
import { InFoot } from "./InFoot";
import type { BeforeSend, EnsureActive, OwnSent } from "./AskCard";
import "../cua/cua-access.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

const specOf = (p: Row) => (p.spec ?? {}) as Row;

/** Whether a part is a `computer_use` part. */
export const isComputerUsePart = (p: Row | null | undefined): boolean => str(specOf(p ?? {}).kind) === "computer_use";

/** The heading of a `computer_use` part, wherever it is drawn. */
export const CUA_PART_HEADING = (): string => t("asks.cua.setUp");

let drawn = 0;

export interface ComputerUsePartProps {
  ask: Row;
  part: Row;
  /** Inside a card (a thread's, the Inbox's): its own row's way out (Open thread, Dismiss) beside Not now. */
  inline?: boolean;
  /** The part's heading level; false when the page draws it already. */
  heading?: "h3" | "h4" | false;
  /** Answerable here now: the member's, open, nothing settling. Not: the panel is read only. */
  live: boolean;
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending (an update to look at, a press too soon). */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, answered first where they are not yet (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
  /** Told as its answer goes (`OwnSent`). */
  onSent?: OwnSent;
  /** The page's foot, once drawn: its answer stands there, where every ask's is (`InFoot`). */
  foot?: HTMLElement | null;
}

export function ComputerUsePart(props: ComputerUsePartProps): JSX.Element {
  const id = `cua-part-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const s = () => specOf(props.part);
  const node = () => str(s().node) || null;
  const extra = createMemo(() => askedExtra(s().permissions), { equals: (a, b) => a.join("\u0000") === b.join("\u0000") });
  const machineRow = useRow("node", node);
  // A row still loading names nothing yet, never "Unknown machine" for a moment.
  const machine = () => str(machineRow()?.name) || (!node() ? t("asks.cua.thisMachine") : machineRow() === undefined ? "" : t("asks.cua.unknown"));
  // "This computer" (CU 8): only the desktop app on the hub's own machine, never a phone or a browser.
  const here = useThisComputer(() => str(node()));
  const answer = () => props.part.answer as Row | undefined;

  // ── Not now: the one answer given here, in one `ask.answer` of its own ──
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const notNow = async (e: Event) => {
    if (busy()) return;
    if (props.beforeSend && !props.beforeSend(e, { kind: "no" })) return;
    setBusy(true);
    setWhy("");
    const [ask, part] = [askId(), pid()];
    try {
      const first = await props.ensureActive?.({ kind: "no" });
      if (first) return void setWhy(first);
      const going = answerFelt(ask, part, { kind: "no" }, expectRev(ask, part));
      props.onSent?.({ kind: "no" }, whyNot(going));
      const a = await going;
      const reason = str((a as { reason?: unknown }).reason);
      if (a.ok) release(ask, part);
      else if (isRewrittenRefusal(reason)) {
        // Rewritten since it was read: the refusal is the look, and the next Not now goes with the revision drawn now.
        refusedAsRewritten(ask, part, REWRITTEN());
        setWhy(REWRITTEN());
      } else if (isInactiveRefusal(reason)) setWhy(ANSWER_EARLIER());
      else setWhy(plainWords(reason, t("asks.notSent")));
    } catch {
      setWhy(t("asks.notSent"));
    } finally {
      setBusy(false);
    }
  };

  const H = (p: { children: JSX.Element }) =>
    props.heading === "h3" ? (
      <h3 class="cua-part-h" id={`${id}-h`}>
        {p.children}
      </h3>
    ) : (
      <h4 class="cua-part-h" id={`${id}-h`}>
        {p.children}
      </h4>
    );

  return (
    <section class={{ "cua-part": true, "cua-part-inl": !!props.inline }} id={id} data-part={pid()} data-kind="computer_use" aria-labelledby={props.heading ? `${id}-h` : undefined} aria-label={props.heading ? undefined : CUA_PART_HEADING()}>
      <Show when={props.heading}>
        <H>{CUA_PART_HEADING()}</H>
      </Show>
      <dl class="u-facts cua-part-facts">
        <Show when={str(s().what)}>
          <div class="long">
            <dt>{t("asks.cua.what")}</dt>
            <dd>{str(s().what)}</dd>
          </div>
        </Show>
        <Show when={machine()}>
          <div>
            <dt>{t("asks.machine")}</dt>
            <dd>{machine()}</dd>
          </div>
        </Show>
      </dl>
      <Show
        when={!answer()}
        fallback={
          <p class="cua-part-done">
            <Ic i={str((answer()?.value as Row | undefined)?.kind) === "no" ? "i-minus" : "i-check"} class="ic s" />
            <span>{cuaAnswerLine(answer())}</span>
          </p>
        }
      >
        <CuaAccessPanel id={`${id}-ap`} node={node()} mode="ask" extra={extra()} readOnly={!props.live} here={here()} heading={props.inline ? "h4" : "h3"} />
        <InFoot foot={props.foot} when={props.live || !!props.trail}>
          <div class="cua-part-acts">
            <Show when={props.live}>
              <button type="button" class="u-btn" data-hold="" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={(e) => void notNow(e)}>
                <span>{CUA_ACT.notNow}</span>
              </button>
            </Show>
            {props.trail}
          </div>
        </InFoot>
        <Show when={why()}>
          <p class="cua-part-why" role="alert">
            {why()}
          </p>
        </Show>
      </Show>
    </section>
  );
}
