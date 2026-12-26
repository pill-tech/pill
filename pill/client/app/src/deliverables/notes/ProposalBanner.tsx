// The banner over the canvas while an agent's proposal waits (DELIVERABLES_UNIFIED_SPEC 9.2, 9.3):
//
//   Rev 13 is proposed  A downside case at 9% growth: 10 cells added. ……… Compare  Reject  [Accept]
//
// A proposal whose base is no longer the head is never accepted, here or in Compare: the hub refuses it, and nothing
// is rebased over what changed since. Its banner says why and offers Keep mine (Keep rev 14 when someone else moved
// the file), Review, and Ask again where Accept would stand.
//
// Iter 1.6: one compact strip (36px; a finger's 44px targets on a touch screen), tokens and no sentence: a `Proposal`
// token, the agent's own summary cut to its line, `Stale` where its base moved (its reason in the tip and to a screen
// reader), and the decisions at the end, with `Edit Rev H` beside them: one press to the editable head.

import { Show } from "solid-js";
import type { ProposalDecision } from "../types";
import type { ProposalBannerModel } from "./notesModel";

export interface ProposalBannerProps {
  model: ProposalBannerModel;
  onDecide?: (decision: ProposalDecision) => void;
  /** Opens Compare (the proposal against its base, or the proposals when none is in view). */
  onReview?: () => void;
  /** "Keep mine": the proposal gives way to the head. */
  onKeepMine?: () => void;
  /** "Ask again": one line to the thread (`model.askAgain`), sent with what waits. */
  onAskAgain?: (line: string) => void;
  busy?: boolean;
  /** Ask again was sent and its turn runs: not offered again meanwhile. */
  askedAgain?: boolean;
  /** `Edit Rev 14` (or `Latest, Rev 14` where the head is only read): its words, beside the decisions. */
  headWords?: string;
  /** Goes straight to the editable head (`onPickRevision(head, { latest: true })`). */
  onEditHead?: () => void;
}

export function ProposalBanner(props: ProposalBannerProps) {
  const stale = () => !!props.model.revision && !props.model.canAccept && !!props.model.askAgain;
  return (
    <Show when={props.model.show}>
      <div class={["dlv-banner", "dlv-proposal", { "is-stale": props.model.stale && !props.model.movedByMe }]} role="region" aria-label="Proposal">
        <p class="dlv-proposal-words">
          <strong class="dlv-proposal-head">{props.model.revision ? "Proposal" : props.model.head}</strong>
          <Show when={props.model.words}>
            <span class="dlv-proposal-sum" title={props.model.words}>
              {props.model.words}
            </span>
          </Show>
          <Show when={props.model.staleWords}>
            <span class="dlv-proposal-stale" title={props.model.staleWords}>
              Stale<span class="u-sr">{`, ${props.model.staleWords}`}</span>
            </span>
          </Show>
        </p>
        <div class="dlv-proposal-actions">
          <Show when={props.onEditHead && props.headWords}>
            <button type="button" class="dlv-btn dlv-head-btn" onClick={() => props.onEditHead?.()}>
              {props.headWords}
            </button>
          </Show>
          <Show
            when={props.model.revision && props.onDecide}
            fallback={
              <Show when={props.onReview}>
                <button type="button" class="dlv-btn" onClick={() => props.onReview?.()}>
                  Review
                </button>
              </Show>
            }
          >
            <Show
              when={stale()}
              fallback={
                <>
                  <Show when={props.onReview}>
                    <button type="button" class="dlv-btn" onClick={() => props.onReview?.()}>
                      Compare
                    </button>
                  </Show>
                  <button type="button" class="dlv-btn" disabled={props.busy} onClick={() => props.onDecide?.("reject")}>
                    Reject
                  </button>
                  <Show when={props.model.canAccept}>
                    <button type="button" class="dlv-btn is-primary" disabled={props.busy} onClick={() => props.onDecide?.("accept")}>
                      Accept
                    </button>
                  </Show>
                </>
              }
            >
              <button type="button" class="dlv-btn" disabled={props.busy} onClick={() => props.onDecide?.("reject")}>
                Reject
              </button>
              <Show when={props.onKeepMine}>
                <button type="button" class="dlv-btn" disabled={props.busy} onClick={() => props.onKeepMine?.()}>
                  {props.model.keepWords}
                </button>
              </Show>
              <Show when={props.onReview}>
                <button type="button" class="dlv-btn" onClick={() => props.onReview?.()}>
                  Review
                </button>
              </Show>
              <Show when={props.onAskAgain && !props.askedAgain}>
                <button type="button" class="dlv-btn is-primary" disabled={props.busy} onClick={() => props.onAskAgain?.(props.model.askAgain)}>
                  Ask again
                </button>
              </Show>
            </Show>
          </Show>
        </div>
      </div>
    </Show>
  );
}
