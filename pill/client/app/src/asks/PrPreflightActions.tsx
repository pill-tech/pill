// A pull request's pre-flight approval, answered on the pull request itself (NI-W2): the part that pins it shows its
// live card (`PrPinnedCard`: head into base, +N −M K files, its checks, Refresh, Open on <forge>, Open), and while it is
// open, the action bar under it (`PrPreflightActions`): what the ask recommends in its solid button (Merge with its
// method, or Approve; `prIntent`), then Request changes (its composer opened in place), each sent at its first press (the
// ask is itself the question; Merge on one that does not ask for it is confirmed first) as `integration.pr_action` with the ask, the part, the pull request drawn (its
// `deliverable`, at the head drawn, `head_sha`) and the ask's revision as drawn (`expect_rev`), which the hub settles as
// the member's answer once the forge took it (where it could not, the action's words say the ask is still open); and a
// quiet Decline, the ask's own No (`ask.answer`). A refusal is said as the hub said it. Its settled chip is
// `prPreflight.ts`'s.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { str } from "../ui";
import { PrActionBar, PrDone, PrFault, type PrActResult } from "../deliverables/pullRequest/PullRequestCard";
import { PrLiveCard } from "../deliverables/pullRequest/PrLiveCard";
import { actOnPr, settlePrAnswer } from "../deliverables/pullRequest/PullRequestAdapter";
import { prSnapshotOf } from "../deliverables/pullRequest/prStore";
import { prActionsOpen, prCardWord, prDoneWord, type MergeMethod, type PrAction, type PrIntent } from "../deliverables/pullRequest/prTypes";
import { answering } from "./askRow";
import { expectRev } from "./expect";
import { refusedAsRewritten, release } from "./held";
import { ANSWER_EARLIER, REWRITTEN, isInactiveRefusal, isRewrittenRefusal } from "./refusal";
import { readPreflight, type PinnedDeliverable } from "./preflightApproval";
import { prAnswer } from "./prPreflight";
import type { BeforeSend, EnsureActive, OwnSent } from "./AskCard";
import "../design/pr-preflight.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

/** The pull request a part pins, live: its head (never the revision the ask was raised at), pressed in place. */
export function PrPinnedCard(props: { pin: PinnedDeliverable; onOpen: () => void }): JSX.Element {
  return (
    <div class="fpp-card">
      <PrLiveCard deliverable={props.pin.deliverable} rev={null} word={prCardWord({ name: props.pin.title })} onOpen={props.onOpen} class="fpp-live" />
    </div>
  );
}

export interface PrPreflightActionsProps {
  ask: Row;
  part: Row;
  pin: PinnedDeliverable;
  /** Answerable here now: the member's, open, nothing settling. */
  live: boolean;
  /** What the ask recommends (`prIntent`): its bar offers that, never the other beside it; both where it says neither. */
  intent: PrIntent;
  /** The ask's own No: "" once the hub took it, else why not. */
  decline: (e: Event) => Promise<string>;
  declineLabel: string;
  /** What ends the card's row (Discuss, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending. */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, or whose answers it would close the ask on, sent first (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
  /** Told as an action at the forge goes: the ask is answered only where the hub settled it with it. */
  onSent?: OwnSent;
}

export function PrPreflightActions(props: PrPreflightActionsProps): JSX.Element {
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  /**
   * What the forge took on an ask it left open. Kept here, not in the bar alone: a merge the hub answers with its merged
   * snapshot takes the bar off the page, and these are the only words that say the ask still waits.
   */
  const [left, setLeft] = createSignal("", { ownedWrite: true });
  /** The forge merged it and the ask was not settled with it. */
  const [mergedOpen, setMergedOpen] = createSignal(false, { ownedWrite: true });
  /** The pull request as last read here (its card keeps it current): what Merge names as its head, which forge it is on. */
  const snap = () => prSnapshotOf(props.pin.deliverable);
  const act = async (a: { action: PrAction; comment?: string; merge_method?: MergeMethod }): Promise<PrActResult> => {
    const ask = askId();
    const part = pid();
    const shown = snap();
    // The pull request drawn, named: the hub acts on this pin alone, at the head drawn (any action), or refuses.
    const head = shown?.head_sha;
    const deliverable = props.pin.deliverable;
    // What the part waits on goes first, and what this answer would close the ask on: nothing is asked of the forge until
    // the hub asks this part.
    const value = prAnswer(a.action, readPreflight(props.part.spec).outwardKind, a.comment);
    const first = await props.ensureActive?.(value);
    if (first) return first;
    const sent = actOnPr({ ask, part, deliverable, ...a, ...(head ? { head_sha: head } : {}), ...expectRev(ask, part) });
    // A screen of this ask showing the hub's record reads it again once the hub took it.
    answering([ask], { answer: sent.then((r) => ({ ok: r.ok })) });
    const r = await sent;
    if (r.ok) release(ask, part);
    else if (isRewrittenRefusal(r.reason)) {
      refusedAsRewritten(ask, part, REWRITTEN());
      return REWRITTEN();
    } else if (isInactiveRefusal(r.reason)) return ANSWER_EARLIER();
    const said = settlePrAnswer(deliverable, r);
    if (r.ok && a.action === "merge" && r.output?.settled === false) setMergedOpen(true);
    // Done at the forge and the ask with it: only then is there anything to go on from.
    if (r.ok && !said && r.output?.settled !== false) props.onSent?.(value, Promise.resolve(null), true);
    // Done at the forge, the ask not settled with it: said so, never as if it were.
    if (!said && r.ok && r.output?.settled === false) {
      const done = prDoneWord(a.action, shown?.forge_name ?? t("asks.pr.forge"), false);
      setLeft(done);
      return { done };
    }
    return said;
  };
  /** Whether No is still an answer: never once the pull request is merged, which would tell the asker it was not. */
  const declines = () => !mergedOpen() && snap()?.state !== "merged";
  // Decline alone, while the pull request is not read yet, or once it is closed (nothing left to act on).
  const [declining, setDeclining] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const declineOnly = async (e: Event) => {
    if (declining()) return;
    setDeclining(true);
    setWhy("");
    setWhy(await props.decline(e));
    setDeclining(false);
  };
  const open = () => {
    const s = snap();
    return s && prActionsOpen(s) ? s : null;
  };
  return (
    <Show when={props.live || props.trail}>
      <div class="fpp-acts">
        <Show when={props.live}>
          <Show
            when={open()}
            fallback={
              <Show when={left() || declines()}>
                <div class="fpp-wait">
                  <Show when={left()}>
                    <PrDone text={left()} />
                  </Show>
                  <Show when={declines()}>
                    <button type="button" class="u-btn quiet fpr-decline" aria-busy={declining() ? "true" : undefined} disabled={declining()} onClick={(e) => void declineOnly(e)}>
                      <span>{props.declineLabel}</span>
                    </button>
                    <Show when={why()}>
                      <PrFault text={why()} />
                    </Show>
                  </Show>
                </div>
              </Show>
            }
          >
            {(s) => <PrActionBar snapshot={s()} act={act} direct={props.intent === "merge"} intent={props.intent} beforeSend={props.beforeSend && ((e) => props.beforeSend!(e, undefined, true))} decline={declines() ? { label: props.declineLabel, run: props.decline } : undefined} />}
          </Show>
        </Show>
        <Show when={props.trail}>
          <div class="nip-acts fpp-trail">{props.trail}</div>
        </Show>
      </div>
    </Show>
  );
}
