// Compare (DELIVERABLES_UNIFIED_SPEC 10), a mode of Expanded: two revisions, side by side from 880px of surface, one at
// a time under it. Its parts beside the two canvases: each side's one-line head (synchronized revision metadata), the
// stepper ("1 of 3", the Changes menu, Previous and Next), and the decision at the foot for a proposal. A proposal that
// meets a change of the file since is never accepted here either: Reject, Keep mine and Ask again (9.3).

import { For, Show } from "solid-js";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import type { CompareLayout } from "./adapterContract";
import type { CompareChange, ProposalBannerModel } from "./notes/notesModel";
import { stepperWords } from "./notes/notesModel";
import { IconTool } from "./ChromeTools";
import type { DeliverableRevisionRecord } from "./types";

/** One side's head: "Rev 12" and who made it; "Proposed rev 13" and "Proposed by Agent". */
export function compareHead(revision: DeliverableRevisionRecord | null, who?: string, latest?: boolean): { name: string; line: string } {
  if (!revision) return { name: "Current", line: "" };
  if (revision.state === "proposed") return { name: `Proposed rev ${revision.seq}`, line: who ? `Proposed by ${who}` : "" };
  return { name: latest ? `Rev ${revision.seq}, latest` : `Rev ${revision.seq}`, line: who ?? "" };
}

/** `what`: what the revision changed, in its maker's words (the after side: a before side is what it is changed from). */
export function CompareSideHead(props: { revision: DeliverableRevisionRecord | null; who?: string; latest?: boolean; side: "before" | "after"; what?: string }) {
  const h = () => compareHead(props.revision, props.who, props.latest);
  return (
    <p class="dlv-cmp-head" data-side={props.side}>
      <strong><bdi dir="ltr">{h().name}</bdi></strong>
      <Show when={h().line}>
        <span class="dlv-cmp-who">{h().line}</span>
      </Show>
      <Show when={props.what}>
        <span class="dlv-cmp-what" title={props.what}>{props.what}</span>
      </Show>
    </p>
  );
}

/** Two pictures: beside each other, or in one frame under a divider. */
export function CompareLayoutPick(props: { value: CompareLayout; onPick: (v: CompareLayout) => void }) {
  return (
    <SegmentedControl class="seg dlv-seg dlv-cmpview" aria-label="Compare layout" value={props.value} onValueChange={(v: string | null) => v && props.onPick(v as CompareLayout)}>
      <SegmentedControlItem value="side">Side by side</SegmentedControlItem>
      <SegmentedControlItem value="slider">Slider</SegmentedControlItem>
    </SegmentedControl>
  );
}

export interface CompareStepperProps {
  changes: readonly CompareChange[];
  at: number;
  onStep: (at: number) => void;
}

/** Previous, then a pill ("1 of 3 Summary!A9:B9 changed") that opens the whole list ("Changes"), then Next. */
export function CompareStepper(props: CompareStepperProps) {
  const total = () => props.changes.length;
  const here = () => props.changes[Math.min(props.at, Math.max(0, total() - 1))];
  return (
    <div class="dlv-stepper" role="group" aria-label="Changes">
      <Show when={total() > 0} fallback={<span class="dlv-tool-word" role="status">No differences</span>}>
        <IconTool icon="i-back" label="Previous change" disabled={total() < 2} onClick={() => props.onStep((props.at - 1 + total()) % total())} />
        <Menu onAction={(v: string) => props.onStep(Number(v))}>
          <MenuTrigger class="dlv-btn dlv-step-pill">
            <span role="status" aria-live="polite">
              <bdi dir="ltr">{stepperWords(props.at, total())}</bdi>
            </span>
            <Show when={here()}>
              <span class="dlv-step-where">
                <bdi dir="ltr">{here()!.where} {here()!.how}</bdi>
              </span>
            </Show>
          </MenuTrigger>
          <MenuContent class="pop upop dlv-menu" side="bottom" align="center" sideOffset={4} collisionPadding={8} aria-label="Changes">
            <For each={props.changes.map((c, i) => ({ c, i }))}>
              {(x) => (
                <MenuItem class="mi" value={String(x.i)}>
                  <bdi dir="ltr">{`${x.c.where} ${x.c.how}`}</bdi>
                </MenuItem>
              )}
            </For>
          </MenuContent>
        </Menu>
        <IconTool icon="i-chev" label="Next change" disabled={total() < 2} onClick={() => props.onStep((props.at + 1) % total())} />
      </Show>
    </div>
  );
}

export interface CompareDecisionProps {
  model: ProposalBannerModel;
  busy?: boolean;
  onAccept?: () => void;
  onReject?: () => void;
  onKeepMine?: () => void;
  onAskAgain?: (line: string) => void;
  askedAgain?: boolean;
}

/**
 * The decision at Compare's foot, for a proposal (10): its words, then Reject and Accept; for one the file moved past,
 * Reject, Keep mine and Ask again, where Accept would stand. Nothing for a revision that is no proposal.
 */
export function CompareDecision(props: CompareDecisionProps) {
  const stale = () => !props.model.canAccept && !!props.model.askAgain;
  return (
    <Show when={props.model.revision}>
      <div class="dlv-foot dlv-decide" role="group" aria-label="Decision">
        <p class="dlv-decide-words">
          <strong>{props.model.head}</strong>
          <Show when={props.model.staleWords}>
            <span>{props.model.staleWords}</span>
          </Show>
        </p>
        <div class="dlv-proposal-actions">
          <Show when={props.onReject}>
            <button type="button" class="dlv-btn" disabled={props.busy} onClick={() => props.onReject?.()}>
              Reject
            </button>
          </Show>
          <Show
            when={stale()}
            fallback={
              <Show when={props.model.canAccept && props.onAccept}>
                <button type="button" class="dlv-btn is-primary" disabled={props.busy} onClick={() => props.onAccept?.()}>
                  Accept
                </button>
              </Show>
            }
          >
            <Show when={props.onKeepMine}>
              <button type="button" class="dlv-btn" disabled={props.busy} onClick={() => props.onKeepMine?.()}>
                {props.model.keepWords}
              </button>
            </Show>
            <Show when={props.onAskAgain && !props.askedAgain}>
              <button type="button" class="dlv-btn is-primary" disabled={props.busy} onClick={() => props.onAskAgain?.(props.model.askAgain)}>
                Ask again
              </button>
            </Show>
          </Show>
        </div>
      </div>
    </Show>
  );
}
